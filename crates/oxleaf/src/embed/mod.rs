//! Video metadata for the editor and agents. Only an explicit resolve contacts oEmbed.
//! A save can use the result without sending any part of the document to a provider.

#![allow(
    clippy::result_large_err,
    reason = "reads and actions return the public oxleaf::Error"
)]

mod http;
mod poster;
mod save;

pub use poster::CopyEmbedPoster;
pub(crate) use save::Posters;

use laravel::cache;
use laravel::time::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use url::Url;

use self::http::{Endpoint, Failure};
use crate::action::{Error, ErrorData, ErrorKind, Permission, Read, ReadCx, ReadMeta};
use crate::auth::LeafAction;
use crate::schema::embed::Parsed;
use crate::schema::{Embed, EmbedStatus};

/// An explicit request for metadata. No endpoint, host or provider HTML comes from the caller.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EmbedResolve {
    /// A YouTube or Vimeo video URL. Include the hash of an unlisted Vimeo video.
    pub url: String,
}

impl Read for EmbedResolve {
    type Output = Embed;

    const META: ReadMeta = ReadMeta {
        name: "embed_resolve",
        struct_name: "EmbedResolve",
        title: "Resolve a video embed",
        description: "Fetches YouTube or Vimeo metadata before inserting a video. Then write the \
            original url, with an optional title, caption and poster asset ID, to an embed field \
            or as the attrs of an embed node in rich text. A save uses the latest resolution and \
            never accepts provider HTML.",
        needs: &[
            Permission::Leaf(LeafAction::Edit),
            Permission::Leaf(LeafAction::Translate),
        ],
        user_only: false,
        cli: true,
        mcp: true,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<Embed, Error> {
        let access = cx.access().summary(cx.principal()).await;
        if !access.sites.iter().any(|site| {
            site.leaf_actions
                .iter()
                .any(|action| matches!(action, LeafAction::Edit | LeafAction::Translate))
        }) {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "Resolving a video requires edit or translate access.",
                ErrorData::PermissionDenied {
                    permission: None,
                    site: None,
                    reason: None,
                },
            ));
        }
        let video = crate::schema::embed::parse(&self.url).ok_or_else(|| {
            Error::invalid_input(
                "/url",
                "unsupported_provider",
                "Enter a YouTube or Vimeo video URL.",
            )
        })?;
        let key = cache_key(&video);
        let (info, refusal) = match fetch(&video).await {
            Ok(info) => (Some(info), None),
            Err(error) if error.kind == ErrorKind::NotAllowedHere => (None, Some(error)),
            Err(error) => return Err(error),
        };
        let snapshot = Snapshot {
            fetched_at: cx.now(),
            info,
            poster: None,
        };
        // A refresh and a worker finishing a copy must not overwrite one another's cache entry.
        snapshot_lock(&key)?
            .get(async || cache::put(&key, &snapshot, SNAPSHOT_TTL).await)
            .await
            .map_err(|_| unavailable())?
            .ok_or_else(unavailable)?;
        if let Some(error) = refusal {
            return Err(error);
        }
        Ok(snapshot.value(&video))
    }
}

const SNAPSHOT_TTL: SignedDuration = SignedDuration::from_hours(24);

fn snapshot_lock(key: &str) -> Result<cache::Lock, Error> {
    cache::lock(&format!("{key}:copy"), SignedDuration::from_secs(60)).map_err(|_| unavailable())
}

/// Keep unlisted hashes out of cache keys. A start offset does not change the metadata.
fn cache_key(video: &Parsed) -> String {
    format!(
        "oxleaf:embed:{}",
        crate::asset::hex(&Sha256::digest(video.url().as_bytes()))
    )
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    fetched_at: Timestamp,
    info: Option<Info>,
    poster: Option<crate::id::AssetId>,
}

#[derive(Serialize, Deserialize)]
struct Info {
    title: String,
    aspect_ratio: String,
    duration: Option<u32>,
    // Only the worker gets this locator. An embed holds a local asset reference.
    thumbnail: Option<String>,
}

impl Snapshot {
    fn value(&self, video: &Parsed) -> Embed {
        let info = self.info.as_ref();
        Embed {
            provider: video.provider.to_owned(),
            id: video.id.clone(),
            url: video.url(),
            start: video.start,
            hash: video.hash.clone(),
            title: info.map(|v| v.title.clone()).unwrap_or_default(),
            caption: None,
            aspect_ratio: info.map_or_else(
                || crate::schema::document::read::DEFAULT_ASPECT_RATIO.to_owned(),
                |v| v.aspect_ratio.clone(),
            ),
            duration: info.and_then(|v| v.duration),
            status: if info.is_some() {
                EmbedStatus::Ok
            } else {
                EmbedStatus::Unavailable
            },
            fetched_at: Some(self.fetched_at),
            poster: self.poster.map(|asset| crate::schema::Poster {
                asset,
                source: crate::schema::PosterSource::Provider,
            }),
        }
    }
}

/// A deliberately small subset of an oEmbed response. In particular, never keep its HTML.
#[derive(Deserialize)]
struct OEmbed {
    #[serde(rename = "type")]
    kind: String,
    title: Option<String>,
    width: u32,
    height: u32,
    duration: Option<u32>,
    thumbnail_url: Option<String>,
}

async fn fetch(video: &Parsed) -> Result<Info, Error> {
    let (endpoint, path) = match video.provider {
        "youtube" => (Endpoint::YouTube, "https://www.youtube.com/oembed"),
        "vimeo" => (Endpoint::Vimeo, "https://vimeo.com/api/oembed.json"),
        _ => return Err(unavailable()),
    };
    let mut url = Url::parse(path).map_err(|_| unavailable())?;
    url.query_pairs_mut()
        .append_pair("url", &video.url())
        .append_pair("format", "json");
    let bytes = endpoint.get(url).await.map_err(|failure| match failure {
        Failure::Status(401 | 403) => private_video(),
        Failure::Status(404) if endpoint == Endpoint::Vimeo && video.hash.is_none() =>
            Error::not_allowed_here(
                "missing_unlisted_hash",
                json!({}),
                "Vimeo could not find this video. For an unlisted video, include the full link with its hash.",
            ),
        Failure::Status(404 | 410) => Error::not_allowed_here(
            "video_unavailable",
            json!({}),
            "The provider could not find this video.",
        ),
        Failure::Limited(retry_after_seconds) => Error::new(
            ErrorKind::RateLimited,
            "The video request limit was reached.",
            ErrorData::RateLimited { retry_after_seconds },
        ),
        _ => unavailable(),
    })?;
    let response: OEmbed = serde_json::from_slice(&bytes).map_err(|_| unavailable())?;
    if response.kind != "video"
        || !(1..=10_000).contains(&response.width)
        || !(1..=10_000).contains(&response.height)
    {
        return Err(unavailable());
    }
    let title = response
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            if endpoint == Endpoint::Vimeo {
                private_video()
            } else {
                unavailable()
            }
        })?;
    if title.chars().any(char::is_control) {
        return Err(unavailable());
    }
    let thumbnail = match endpoint {
        Endpoint::Vimeo => response
            .thumbnail_url
            .and_then(|raw| Url::parse(&raw).ok())
            .filter(|url| Endpoint::VimeoPoster.allows(url) && url.path().starts_with("/video/"))
            .map(String::from),
        _ => None,
    };
    let (mut a, mut b) = (response.width, response.height);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    Ok(Info {
        title: title
            .chars()
            .take(crate::schema::document::references::MAX_EMBED_TITLE)
            .collect(),
        aspect_ratio: format!("{}/{}", response.width / a, response.height / a),
        duration: response.duration,
        thumbnail,
    })
}

fn private_video() -> Error {
    Error::not_allowed_here(
        "private_video",
        json!({}),
        "The provider has restricted this video.",
    )
}

fn unavailable() -> Error {
    Error::new(
        ErrorKind::Unavailable,
        "Video metadata is unavailable. Try again later.",
        ErrorData::None,
    )
}
