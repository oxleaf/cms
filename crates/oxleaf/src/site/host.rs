//! Host handling: the host key of a request, resolving a host and a path to a site, the global
//! middleware [`HostResolver`] that takes the place of the framework's trusted-hosts check, the
//! route middleware [`AdminOrigin`], and [`current`] and [`host_match`].

use std::net::Ipv6Addr;
use std::sync::Arc;
use std::task::Poll;

use laravel::config::app::Environment;
use laravel::http::{Method, Middleware, Next, Request, Response, header};
use serde_json::{Value, json};

use super::registry::{Site, SiteGroup, SiteRegistry};

/// What [`SiteRegistry::resolve`] finds for a host and a path.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum HostResolution {
    /// The host key is missing or is not a known host key.
    UnknownHost,
    /// The host key is a known host key: whether it is the admin's, and the site of the path.
    Known(HostMatch),
}

/// A known host, and the site of the path on it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HostMatch {
    /// The request's host key is the admin host key.
    pub admin_origin: bool,
    /// `None` on a known host where no site has the path: an admin-only host, the `APP_URL`
    /// host, a path outside every prefix.
    pub site: Option<SiteContext>,
}

/// The site of a request.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SiteContext {
    /// The site the request's host and path resolve to.
    pub site: Site,
    /// The group of that site.
    pub site_group: SiteGroup,
    /// `site.locale()`: the canonical locale of the site.
    pub locale: String,
    /// The path within the site: starts with `/`, the prefix removed.
    pub path: String,
}

/// A query reads the site of the request: `Leaf::<Article>::query().site(&context)`.
impl crate::query::SiteKey for SiteContext {
    fn site_handle(&self) -> &str {
        self.site.handle()
    }
}

/// The host key of a request's host: the host lowercased, one trailing dot removed from the host
/// name, and a port of 80 or 443 removed; any other port stays part of the key. `None` for a
/// request without a host. An IPv6 literal keeps its brackets and takes the compressed form, as an
/// origin's host does.
pub(crate) fn host_key(host: &str) -> Option<String> {
    let (name, port) = match host.strip_prefix('[') {
        Some(rest) => match rest.split_once(']') {
            Some((literal, after)) => {
                let name = literal.parse::<Ipv6Addr>().map_or_else(
                    |_| format!("[{}]", literal.to_ascii_lowercase()),
                    |address| format!("[{address}]"),
                );
                (name, after.strip_prefix(':').or(Some(after)))
            }
            None => (host.to_ascii_lowercase(), None),
        },
        None => {
            let (name, port) = match host.rsplit_once(':') {
                Some((name, port)) => (name, Some(port)),
                None => (host, None),
            };
            let name = name.to_ascii_lowercase();
            let name = name.strip_suffix('.').map(str::to_owned).unwrap_or(name);
            (name, port)
        }
    };
    if name.is_empty() {
        return None;
    }
    let port = port.filter(|port| !port.is_empty()).and_then(|port| {
        // Leading zeros are allowed, as in an origin: `:08443` is 8443.
        let number = port
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| match port.trim_start_matches('0') {
                "" => Some(0),
                digits => digits.parse::<u16>().ok(),
            })
            .flatten();
        match number {
            Some(80 | 443) => None,
            Some(number) => Some(number.to_string()),
            // Not a port: kept as it is, so the key matches no known host key.
            None => Some(port.to_ascii_lowercase()),
        }
    });
    Some(match port {
        Some(port) => format!("{name}:{port}"),
        None => name,
    })
}

impl SiteRegistry {
    /// Resolves a raw host value and a request path without its query string.
    ///
    /// The host is `UnknownHost` when its host key is missing or is not a known host key: the host
    /// key of a site, the admin host key or the host key of `APP_URL`. On a known host, the site is
    /// the one with that host key whose prefix matches the path, the longest prefix winning; a
    /// prefix `P` matches when it is `""`, equals the path, or is followed by `/` in it. The
    /// comparison is on the path as received: case-sensitive, percent-encoding untouched.
    #[must_use]
    pub fn resolve(&self, host: &str, path: &str) -> HostResolution {
        self.resolve_key(host_key(host).as_deref(), path)
    }

    fn resolve_key(&self, key: Option<&str>, path: &str) -> HostResolution {
        let Some(key) = key.filter(|key| self.is_known_host_key(key)) else {
            return HostResolution::UnknownHost;
        };
        let site = self
            .sites()
            .filter(|site| site.host_key() == key && prefix_matches(site.prefix(), path))
            .max_by_key(|site| site.prefix().len())
            .map(|site| {
                let rest = &path[site.prefix().len()..];
                SiteContext {
                    site: site.clone(),
                    site_group: self
                        .group_of(site.handle())
                        .expect("a site of the registry has a group")
                        .clone(),
                    locale: site.locale().to_owned(),
                    path: if rest.is_empty() { "/" } else { rest }.to_owned(),
                }
            });
        HostResolution::Known(HostMatch {
            admin_origin: key == self.admin_host_key(),
            site,
        })
    }
}

fn prefix_matches(prefix: &str, path: &str) -> bool {
    prefix.is_empty()
        || path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The key under which [`HostResolver`] attaches the match to the request's context. The value
/// is a small JSON object (`admin_origin`, `site`, `path`); [`host_match`] rebuilds the
/// `HostMatch` from it and the registry.
const CONTEXT_KEY: &str = "oxleaf.site.host_match";

/// The global middleware that takes the place of the framework's trusted-hosts check.
/// `OxleafServiceProvider` puts it where the framework's `TrustHosts` was, before routing and
/// before every middleware that starts a session or sets a cookie, and removes `TrustHosts`; an app
/// adds nothing.
///
/// It resolves every request with the [`SiteRegistry`] alone. An unknown host gets a plain 404 that
/// names the host, and the request goes no further. On a known host it attaches the [`HostMatch`]
/// to the request, where [`current`] and [`host_match`] read it, and passes the request on.
///
/// The framework answers its health route (`/up`, registered with `Routing::health`) before any
/// middleware, so a load balancer's probe by address never reaches `HostResolver`, which has no
/// exemption of its own.
#[derive(Clone, Debug)]
pub struct HostResolver {
    registry: Arc<SiteRegistry>,
}

impl HostResolver {
    pub(crate) fn new(registry: Arc<SiteRegistry>) -> HostResolver {
        HostResolver { registry }
    }
}

impl Middleware for HostResolver {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let key = request_host(&request).as_deref().and_then(host_key);
        match self.registry.resolve_key(key.as_deref(), request.path()) {
            HostResolution::UnknownHost => Ok(unknown_host(&self.registry, key.as_deref())),
            HostResolution::Known(host_match) => {
                // A dedicated admin host needs a landing page. Keep the cookie path, mail
                // links and every existing admin URL under the canonical /admin prefix.
                if host_match.admin_origin
                    && request.path() == "/"
                    && matches!(*request.method(), Method::GET | Method::HEAD)
                    && self.registry.app_host_key() != key.as_deref()
                    && !self
                        .registry
                        .sites()
                        .any(|site| site.host_key() == self.registry.admin_host_key())
                {
                    return Ok(Response::new("")
                        .with_status(302)
                        .with_header(header::LOCATION, "/admin")
                        .with_header(header::CACHE_CONTROL, "no-store"));
                }
                attach(&host_match);
                Ok(next.run(request).await)
            }
        }
    }
}

/// The request's host as the framework reports it: the authority of the request's origin, which is
/// the `X-Forwarded-Host` of a trusted proxy, else the `Host` header, else the URI's authority (the
/// `:authority` of HTTP/2), with its port. `None` when the request has none of them: the
/// framework's origin then falls back to a host of its own.
pub(super) fn request_host(request: &Request) -> Option<String> {
    let origin = request.origin();
    let reported = origin
        .split_once("://")
        .map_or(origin.as_str(), |(_, authority)| authority);
    let forwarded = request
        .header("x-forwarded-host")
        .and_then(|value| value.split(',').next())
        .map(str::trim);
    let host = request.header(header::HOST);
    let authority = request
        .uri()
        .authority()
        .map(|authority| authority.as_str());
    [forwarded, host, authority]
        .into_iter()
        .flatten()
        .any(|source| source == reported)
        .then(|| reported.to_owned())
}

/// The answer for an unknown host. It passes no session or cookie middleware, so it carries no
/// `Set-Cookie`. A request without a host has the empty key. The key is quoted as it is: the
/// framework lets only valid host names and ports reach the middleware.
fn unknown_host(registry: &SiteRegistry, key: Option<&str>) -> Response {
    let production = matches!(laravel::config().app.env, Environment::Production);
    let body = if production {
        "Unknown host".to_owned()
    } else {
        format!(
            "Unknown host \"{}\". Known hosts: {}",
            key.unwrap_or_default(),
            registry.known_host_keys().join(", ")
        )
    };
    Response::new(body)
        .with_status(400)
        .with_header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .with_header(header::CACHE_CONTROL, "no-store")
}

/// Attaches the match to the request's context.
fn attach(host_match: &HostMatch) {
    let site = host_match.site.as_ref();
    laravel::context::add_hidden(
        CONTEXT_KEY,
        json!({
            "admin_origin": host_match.admin_origin,
            "site": site.map(|context| context.site.handle()),
            "path": site.map(|context| context.path.as_str()),
        }),
    );
}

/// The site of the current request. `None` outside a request, on `/up`, and on a known host
/// where no site matches.
///
/// It works in every middleware after [`HostResolver`], in route handlers of the app and of
/// Oxleaf, and in code they call, without the request as an argument.
#[must_use]
pub fn current() -> Option<SiteContext> {
    host_match()?.site
}

/// The host match of the current request. `None` outside a request and on `/up`.
#[must_use]
pub fn host_match() -> Option<HostMatch> {
    // The framework's context helpers panic outside the application: ask first.
    let context = laravel::context::Context::current()?;
    if !context.is_request() {
        return None;
    }
    let stored = laravel::context::get_hidden::<Value>(CONTEXT_KEY)?;
    let registry = registry()?;
    let admin_origin = stored.get("admin_origin")?.as_bool()?;
    let site = match (stored.get("site")?, stored.get("path")?) {
        (Value::String(handle), Value::String(path)) => {
            let site = registry.site(handle)?;
            Some(SiteContext {
                site: site.clone(),
                site_group: registry.group_of(handle)?.clone(),
                locale: site.locale().to_owned(),
                path: path.clone(),
            })
        }
        _ => None,
    };
    Some(HostMatch { admin_origin, site })
}

/// The app's `SiteRegistry`. The provider registers it as a finished instance, so the container
/// hands it out on the first poll (as `oxleaf::clock::now()` reads the clock).
fn registry() -> Option<Arc<SiteRegistry>> {
    match crate::install::poll_once(laravel::resolve::<SiteRegistry>()) {
        Poll::Ready(Ok(registry)) => Some(registry.into()),
        Poll::Ready(Err(_)) | Poll::Pending => None,
    }
}

/// The route middleware of every route under a system path: `/admin`, `/mcp` and the test-mode
/// endpoints are served on the admin origin only.
///
/// The routes sit in the route domain of the admin's host ([`admin_routes`]), so on another host
/// name a system path matches no route and reaches the site handler like any unrouted path. A
/// route domain compares hosts without the port, so this middleware keeps the origin exact: on the
/// admin origin it passes the request to the route; on another origin of the admin's host name it
/// does not run the route and answers the framework's own not-found response.
///
/// ```ignore
/// router.get("/admin/login", login).middleware(oxleaf::site::AdminOrigin);
/// ```
#[derive(Clone, Copy, Default, Debug)]
pub struct AdminOrigin;

impl Middleware for AdminOrigin {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if host_match().is_some_and(|host_match| host_match.admin_origin) {
            Ok(next.run(request).await)
        } else {
            Err(laravel::abort(404))
        }
    }
}

/// Registers routes under a system path inside the route domain of the admin's host: its host
/// without the port. When the admin's host is one a route domain cannot hold (a bracketed IPv6
/// literal), the routes are registered without a domain. Each route still carries [`AdminOrigin`].
pub(crate) fn admin_routes(
    router: &mut laravel::routing::Router,
    admin_origin: &str,
    routes: impl FnOnce(&mut laravel::routing::Router),
) {
    match super::route_domain(admin_origin) {
        Some(domain) => router.domain(&domain).group(routes),
        None => routes(router),
    }
}

/// Reserves the first path segment `__oxleaf` on the admin origin: in the route domain of the
/// admin's host, a fallback for the prefix `/__oxleaf`, outside every middleware group and behind
/// [`AdminOrigin`], answers the framework's own not-found response for GET and HEAD; the framework
/// answers every other method with its own 404 before any middleware. A path there
/// that no route serves, such as an endpoint of test mode while test mode is off, never reaches the
/// site handler of a site on that origin or its CSRF check, and carries no cookie. The framework
/// consults a fallback only when no route matches, so the routes under the prefix, such as the
/// asset endpoints on every host, still answer. On another host name the paths stay ordinary site
/// paths.
pub(crate) fn reserve_oxleaf_paths(app: &mut laravel::container::Registrar, admin_origin: &str) {
    let admin_origin = admin_origin.to_owned();
    app.routing().routes(move |router| {
        admin_routes(router, &admin_origin, |router| {
            router.prefix("/__oxleaf").group(|router| {
                router.fallback(not_found).middleware(AdminOrigin);
            });
        });
    });
}

/// The framework's own not-found response.
async fn not_found() -> laravel::Result<Response> {
    Err(laravel::abort(404))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_key_of_a_request_follows_section_3_2() {
        let cases = [
            ("alpha.test", Some("alpha.test")),
            ("ALPHA.TEST", Some("alpha.test")),
            ("alpha.test.", Some("alpha.test")),
            ("alpha.test:443", Some("alpha.test")),
            ("alpha.test:80", Some("alpha.test")),
            ("alpha.test.:443", Some("alpha.test")),
            ("Evil.Test:8000", Some("evil.test:8000")),
            ("beta.test:8443", Some("beta.test:8443")),
            ("beta.test:08443", Some("beta.test:8443")),
            ("10.0.0.5:8080", Some("10.0.0.5:8080")),
            ("[::1]", Some("[::1]")),
            ("[0:0:0:0:0:0:0:1]:8443", Some("[::1]:8443")),
            ("[FE80::1]:443", Some("[fe80::1]")),
            ("alpha.test:", Some("alpha.test")),
            ("alpha.test:x", Some("alpha.test:x")),
            ("alpha.test:99999", Some("alpha.test:99999")),
            ("", None),
            (":8000", None),
        ];
        for (host, expected) in cases {
            assert_eq!(host_key(host).as_deref(), expected, "{host:?}");
        }
    }

    #[test]
    fn a_prefix_matches_itself_and_the_paths_below_it() {
        assert!(prefix_matches("", "/anything"));
        assert!(prefix_matches("", ""));
        assert!(prefix_matches("/nl", "/nl"));
        assert!(prefix_matches("/nl", "/nl/"));
        assert!(prefix_matches("/nl", "/nl/over-ons"));
        assert!(!prefix_matches("/nl", "/nlx"));
        assert!(!prefix_matches("/nl", "/NL/x"));
        assert!(!prefix_matches("/nl/be", "/nl"));
    }

    #[test]
    fn outside_the_application_there_is_no_host_match() {
        assert_eq!(host_match(), None);
        assert_eq!(current(), None);
    }

    #[laravel::test]
    async fn outside_a_request_there_is_no_host_match() {
        let app = laravel::Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .create();

        assert_eq!(app.scope(async || host_match()).await, None);
        assert_eq!(app.scope(async || current()).await, None);
    }
}
