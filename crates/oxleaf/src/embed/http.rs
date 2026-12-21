//! The only outbound requests made for embeds. Each hop gets a new connection pool,
//! a checked DNS answer and the original hostname for TLS.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use laravel::config::cache::{Cache, StoreConfig};
use laravel::http::client::{Client, reqwest};
use laravel::rate_limit::{self, Limit};
use laravel::stream::TryStreamExt;
use url::Url;

const MAX_REDIRECTS: usize = 3;
const REQUESTS_PER_MINUTE: u32 = 60;

/// A redirect cannot change providers or turn a metadata request into an image download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Endpoint {
    YouTube,
    Vimeo,
    YouTubePoster,
    VimeoPoster,
}

impl Endpoint {
    fn host(self) -> &'static str {
        match self {
            Self::YouTube => "www.youtube.com",
            Self::Vimeo => "vimeo.com",
            Self::YouTubePoster => "i.ytimg.com",
            Self::VimeoPoster => "i.vimeocdn.com",
        }
    }

    pub(super) fn allows(self, url: &Url) -> bool {
        url.scheme() == "https"
            && url.host_str() == Some(self.host())
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && url.as_str().len() <= 4096
    }

    fn max_bytes(self) -> usize {
        match self {
            Self::YouTube | Self::Vimeo => 64 * 1024,
            Self::YouTubePoster | Self::VimeoPoster => 5 * 1024 * 1024,
        }
    }

    pub(super) async fn get(self, url: Url) -> Result<Vec<u8>, Failure> {
        if !keeps_quota(&laravel::config().cache) {
            return Err(Failure::Transport);
        }
        let seconds = match self {
            Self::YouTube | Self::Vimeo => 4,
            Self::YouTubePoster | Self::VimeoPoster => 10,
        };
        // One deadline across DNS, redirects, header and body reads, even for a slow trickle.
        tokio::time::timeout(Duration::from_secs(seconds), self.download(url))
            .await
            .map_err(|_| Failure::Timeout)?
    }

    async fn download(self, mut url: Url) -> Result<Vec<u8>, Failure> {
        for hop in 0..=MAX_REDIRECTS {
            if !self.allows(&url) {
                return Err(Failure::Destination);
            }
            let host = self.host();
            let bucket = format!("oxleaf:embed:{host}");
            if let Err(over) = rate_limit::attempt(&bucket, Limit::per_minute(REQUESTS_PER_MINUTE))
                .await
                .map_err(|_| Failure::Transport)?
            {
                let seconds = over.retry_after().as_nanos().div_ceil(1_000_000_000);
                return Err(Failure::Limited(
                    u32::try_from(seconds).unwrap_or(60).max(1),
                ));
            }
            let address = checked_address(lookup(host).await?)?;
            let response = client(host, address)
                .get(url.as_str())
                .redact_url()
                .header("Accept-Encoding", "identity")
                .stream()
                .await
                .map_err(|_| Failure::Transport)?;
            match response.status().as_u16() {
                200 => {}
                301 | 302 | 303 | 307 | 308 if hop < MAX_REDIRECTS => {
                    let location = response.header("location").ok_or(Failure::Destination)?;
                    url = url.join(location).map_err(|_| Failure::Destination)?;
                    continue;
                }
                300..=399 => return Err(Failure::Destination),
                429 => return Err(Failure::Limited(60)),
                code => return Err(Failure::Status(code)),
            }
            let limit = self.max_bytes();
            if let Some(size) = response.header("content-length")
                && size.parse::<usize>().ok().is_none_or(|size| size > limit)
            {
                return Err(Failure::TooLarge);
            }
            let mut chunks = response.chunks();
            let mut bytes = Vec::new();
            while let Some(chunk) = chunks.try_next().await.map_err(|_| Failure::Transport)? {
                if chunk.len() > limit - bytes.len() {
                    return Err(Failure::TooLarge);
                }
                bytes.extend_from_slice(&chunk);
            }
            return Ok(bytes);
        }
        Err(Failure::Destination)
    }
}

/// No URLs in diagnostics: an unlisted video's URL contains its access hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Destination,
    TooLarge,
    Timeout,
    Transport,
    Limited(u32),
    Status(u16),
}

// A discard store reports success for every first attempt and forgets it immediately.
// A failover that can select it would make the quota ineffective during an outage.
fn keeps_quota(cache: &Cache) -> bool {
    let mut stores = vec![&cache.default];
    let mut checked = std::collections::HashSet::new();
    while let Some(name) = stores.pop() {
        if checked.insert(name) {
            match cache.stores.get(name) {
                Some(StoreConfig::Discard) | None => return false,
                Some(StoreConfig::Failover(group)) => stores.extend(&group.stores),
                Some(_) => {}
            }
        }
    }
    true
}

fn client(host: &'static str, address: SocketAddr) -> Client {
    Client::new().configure_transport(move |transport| {
        transport
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_gzip()
            .no_brotli()
            .no_zstd()
            .no_deflate()
            .resolve(host, address)
    })
}

async fn lookup(host: &'static str) -> Result<Vec<IpAddr>, Failure> {
    #[cfg(feature = "testing")]
    if let Some(answer) = crate::testing::embed_addresses(host).await {
        return Ok(answer);
    }
    tokio::net::lookup_host((host, 443))
        .await
        .map(|addresses| addresses.map(|a| a.ip()).collect())
        .map_err(|_| Failure::Transport)
}

fn checked_address(answers: Vec<IpAddr>) -> Result<SocketAddr, Failure> {
    let first = answers.first().ok_or(Failure::Transport)?;
    if !answers.iter().all(|ip| public(*ip)) {
        return Err(Failure::Destination);
    }
    Ok(SocketAddr::new(*first, 443))
}

// Exclude special-purpose IPv4 blocks and restrict IPv6 to public unicast. In particular,
// mapped IPv4, NAT64, 6to4 and other transition ranges must not reach a local service.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && !matches!(
                    ip.octets(),
                    [0 | 224..=255, ..]
                        | [100, 64..=127, ..]
                        | [192, 0, 0, _]
                        | [192, 88, 99, _]
                        | [198, 18..=19, ..]
                )
        }
        IpAddr::V6(ip) => {
            let [first, second, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&first)
                && !matches!(
                    (first, second),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The HTTP fake intercepts requests before reqwest builds a transport. Exercise that
    /// last step separately with an unresolvable name and a local listener. The listener
    /// closes immediately, so no certificate or outside connection is needed.
    #[laravel::test]
    async fn the_transport_connects_to_the_pinned_socket() {
        let app = laravel::Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .create();
        app.scope(async || {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .expect("test listener");
            let address = listener.local_addr().expect("assigned address");
            let request = client("poster.invalid", address).get("https://poster.invalid/image.jpg");
            let accept = async {
                let (socket, _) = listener.accept().await.expect("pinned connection");
                assert_eq!(socket.local_addr().expect("local address"), address);
            };
            let request = async {
                assert!(request.stream().await.is_err());
            };
            tokio::time::timeout(Duration::from_secs(3), async {
                tokio::join!(accept, request);
            })
            .await
            .expect("connection reached the pinned address");
        })
        .await;
    }
}
