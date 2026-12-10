//! Requests to a test's app.
//!
//! A request goes to the app's router as a server would hand it over: through the kernel, the
//! global middleware, routing and error handling, without a socket. The kit sends nothing the test
//! did not ask for, apart from the host and the content headers of a body.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use laravel::axum::body::Body;
use laravel::axum::extract::ConnectInfo;
use laravel::axum::http::{HeaderName, HeaderValue, Request, Version, header};
use laravel::http::Method;
use serde_json::Value;
use tower_service::Service;

use super::TestApp;

/// A request to send to a test's app, from [`TestApp::request`].
#[must_use = "a request does nothing until `send` is called"]
pub struct TestRequest<'a> {
    app: &'a TestApp,
    method: String,
    path: String,
    host: Host,
    version: Version,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    /// Whether a body goes with its `Content-Length` header (the default).
    content_length: bool,
    /// The user whose new admin session the request carries, from `Acting::request`.
    session: Option<SessionFor>,
    /// The request header that carries the client's asset version: when the app answers `409`
    /// with the same header, the request is sent again with its value.
    asset_version: Option<&'static str>,
    /// The client address the connection reports; the loopback address without it.
    client_ip: Option<IpAddr>,
}

/// The user a session-carrying request signs in when it is sent.
struct SessionFor {
    name: String,
    email: String,
}

/// Where a request goes.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Host {
    /// The admin origin, because the test named no host. An HTTP/1.0 request then has none.
    Default,
    /// The admin origin, named by the test.
    AdminOrigin,
    /// The origin and prefix of a site.
    Site(String),
    /// Any `Host` header.
    Named(String),
}

/// The response to a [`TestRequest`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TestResponse {
    /// The HTTP status code.
    pub status: u16,
    /// The headers in the order the app sent them, names in lower case.
    pub headers: Vec<(String, String)>,
    /// The body as the app sent it, in bytes.
    pub body: Vec<u8>,
}

impl<'a> TestRequest<'a> {
    pub(crate) fn new(app: &'a TestApp, method: &str, path: &str) -> Self {
        Self {
            app,
            method: method.to_owned(),
            path: path.to_owned(),
            host: Host::Default,
            version: Version::HTTP_11,
            headers: Vec::new(),
            body: Vec::new(),
            content_length: true,
            session: None,
            asset_version: None,
            client_ip: None,
        }
    }

    /// The request carries the cookie of a new admin session of the user with this email, started
    /// when the request is sent as a successful sign-in starts one. A `Cookie` header the test sets
    /// itself wins.
    pub(crate) fn signed_in(mut self, name: &str, email: &str) -> Self {
        self.session = Some(SessionFor {
            name: name.to_owned(),
            email: email.to_owned(),
        });
        self
    }

    /// The host and prefix of a site: the request goes to the site's origin, and the path of
    /// [`TestApp::request`] is the path within the site. `site("demo-nl")` with `/over-ons`
    /// sends `GET /nl/over-ons` with `Host: localhost:8000`.
    ///
    /// # Panics
    ///
    /// [`send`](Self::send) panics when the app has no site with this handle.
    pub fn site(mut self, handle: &str) -> Self {
        self.host = Host::Site(handle.to_owned());
        self
    }

    /// The admin origin (`OXLEAF_ADMIN_URL`, else `APP_URL`): the default.
    pub fn admin_origin(mut self) -> Self {
        self.host = Host::AdminOrigin;
        self
    }

    /// Any `Host` header. Without `host`, `site` or `admin_origin` the request goes to the admin
    /// origin.
    pub fn host(mut self, host: &str) -> Self {
        self.host = Host::Named(host.to_owned());
        self
    }

    /// The client address the request comes from, which `request.ip()` reports for it.
    ///
    /// # Panics
    ///
    /// Panics when `ip` is not an IPv4 or IPv6 address.
    pub fn client_ip(mut self, ip: &str) -> Self {
        self.client_ip = Some(
            ip.parse()
                .unwrap_or_else(|_| panic!("{ip:?} is not an IP address")),
        );
        self
    }

    /// The HTTP version: `"1.0"`, `"1.1"` (the default) or `"2"`. An HTTP/1.0 request carries a
    /// `Host` header only when the test names a host with `host`, `site` or `admin_origin`, and
    /// its URI has no authority; an HTTP/2 request carries its host as the URI's authority (the
    /// `:authority` pseudo-header), without a `Host` header.
    ///
    /// # Panics
    ///
    /// Panics for any other version.
    pub fn http_version(mut self, version: &str) -> Self {
        self.version = match version {
            "1.0" => Version::HTTP_10,
            "1.1" => Version::HTTP_11,
            "2" => Version::HTTP_2,
            other => {
                panic!("{other:?} is not an HTTP version of the kit: \"1.0\", \"1.1\" or \"2\"")
            }
        };
        self
    }

    /// A request header. A later value replaces an earlier one of the same name.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers
            .retain(|(existing, _)| !existing.eq_ignore_ascii_case(name));
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// The request carries the app's current asset version in `header`: when the app refuses the
    /// version the request sent (none, or the test's own) with a `409` that names the current one
    /// in the same header, the request is sent again with it.
    pub(crate) fn asset_version_in(mut self, header: &'static str) -> Self {
        self.asset_version = Some(header);
        self
    }

    /// `Authorization: Bearer <token>`: an agent token on `/mcp`.
    pub fn bearer(self, token: &str) -> Self {
        self.header("authorization", &format!("Bearer {token}"))
    }

    /// A JSON body, with `Content-Type: application/json`.
    pub fn json(self, body: Value) -> Self {
        self.body("application/json", body.to_string().into_bytes())
    }

    /// A body of any content type.
    pub fn body(mut self, content_type: &str, bytes: Vec<u8>) -> Self {
        self.body = bytes;
        self.header("content-type", content_type)
    }

    /// Sends the body without its `Content-Length` header, as a client sends a body whose length it
    /// does not declare (chunked).
    pub fn without_content_length(mut self) -> Self {
        self.content_length = false;
        self
    }

    /// Sends the request and reads the whole response. It never follows a redirect.
    ///
    /// # Panics
    ///
    /// Panics when the method, the path, the host or a header is not valid HTTP, and when the
    /// response body fails part way. A request of `Acting::request` panics with `<name> cannot sign
    /// in` for a user who is not active.
    pub async fn send(mut self) -> TestResponse {
        if let Some(session) = self.session.take() {
            let cookie = session.start(self.app).await;
            if !self
                .headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("cookie"))
            {
                self.headers.push(("cookie".to_owned(), cookie));
            }
        }
        let application = self.app.app();
        let sites = self.app.sites();
        let path = if self.path.starts_with('/') {
            self.path
        } else {
            format!("/{}", self.path)
        };
        let (scheme, admin_host) = origin(sites.admin_origin());
        let (scheme, host, path) = match &self.host {
            Host::Default | Host::AdminOrigin => (scheme, admin_host, path),
            Host::Named(host) => (scheme, host.clone(), path),
            Host::Site(handle) => {
                let site = sites
                    .site(handle)
                    .unwrap_or_else(|| panic!("the app has no site {handle:?}"));
                let (scheme, host) = origin(site.origin());
                (scheme, host, site.url_path(&path))
            }
        };
        let method = Method::from_bytes(self.method.as_bytes())
            .unwrap_or_else(|_| panic!("{:?} is not an HTTP method", self.method));

        // HTTP/1.0 sends the path alone, with a `Host` header only when the test named a host;
        // HTTP/1.1 the `Host` header; HTTP/2 the host as the URI's authority.
        let (uri, host_header) = match self.version {
            Version::HTTP_10 => (path.clone(), (self.host != Host::Default).then_some(&host)),
            Version::HTTP_2 => (format!("{scheme}://{host}{path}"), None),
            _ => (format!("{scheme}://{host}{path}"), Some(&host)),
        };
        let wire = Wire {
            method,
            version: self.version,
            uri,
            host: host_header.cloned(),
            headers: self.headers,
            body: self.body,
            content_length: self.content_length,
            client_ip: self.client_ip.unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        };
        let Some(version_header) = self.asset_version else {
            return wire.send(application, None).await;
        };
        let first = wire.send(application, None).await;
        match (first.status, first.header(version_header)) {
            (409, Some(current)) if !wire.has_header(version_header) => {
                let current = current.to_owned();
                wire.send(application, Some((version_header, &current)))
                    .await
            }
            _ => first,
        }
    }
}

/// A request as it goes on the wire, which a request with an asset version may send twice.
struct Wire {
    method: Method,
    version: Version,
    uri: String,
    host: Option<String>,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    content_length: bool,
    client_ip: IpAddr,
}

impl Wire {
    fn has_header(&self, name: &str) -> bool {
        self.headers
            .iter()
            .any(|(existing, _)| existing.eq_ignore_ascii_case(name))
    }

    /// Sends the request through the app's router, with a further header (the asset version) when
    /// one is given, and reads the whole response.
    async fn send(
        &self,
        application: &laravel::Application,
        version: Option<(&str, &str)>,
    ) -> TestResponse {
        let mut request = Request::builder()
            .method(self.method.clone())
            .version(self.version)
            .uri(&self.uri)
            .body(Body::from(self.body.clone()))
            .unwrap_or_else(|error| panic!("the request to {} is not valid: {error}", self.uri));
        let headers = request.headers_mut();
        if let Some(host) = &self.host {
            headers.insert(header::HOST, header_value("host", host));
        }
        if !self.body.is_empty() && self.content_length {
            headers.insert(header::CONTENT_LENGTH, HeaderValue::from(self.body.len()));
        }
        for (name, value) in &self.headers {
            let name = HeaderName::try_from(name.as_str())
                .unwrap_or_else(|_| panic!("{name:?} is not a header name"));
            headers.insert(name.clone(), header_value(name.as_str(), value));
        }
        if let Some((name, value)) = version {
            let name = HeaderName::try_from(name)
                .unwrap_or_else(|_| panic!("{name:?} is not a header name"));
            headers.insert(name.clone(), header_value(name.as_str(), value));
        }
        // What a server adds for every connection: where the request came from.
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from((self.client_ip, 0))));

        let mut router = application.clone().into_router();
        let response = match router.call(request).await {
            Ok(response) => response,
            Err(never) => match never {},
        };
        let (parts, body) = response.into_parts();
        let body = laravel::axum::body::to_bytes(body, usize::MAX)
            .await
            .unwrap_or_else(|error| panic!("the response body of {} failed: {error}", self.uri));

        TestResponse {
            status: parts.status.as_u16(),
            headers: parts
                .headers
                .iter()
                .map(|(name, value)| {
                    (
                        name.as_str().to_owned(),
                        String::from_utf8_lossy(value.as_bytes()).into_owned(),
                    )
                })
                .collect(),
            body: body.to_vec(),
        }
    }
}

impl SessionFor {
    /// Starts the session as the test-mode sign-in does, and returns the `Cookie` header's value.
    ///
    /// # Panics
    ///
    /// Panics with `<name> cannot sign in` for a user who is not active (invited or deactivated),
    /// and when the session cannot be stored.
    async fn start(&self, app: &TestApp) -> String {
        let started = app
            .scope(async || super::mode::login(&self.email).await)
            .await
            .unwrap_or_else(|error| panic!("a session for {} was not stored: {error}", self.name))
            .unwrap_or_else(|| {
                panic!(
                    "{} cannot sign in: only an active user has an admin session",
                    self.name
                )
            });
        started
            .cookie
            .split(';')
            .next()
            .unwrap_or_default()
            .to_owned()
    }
}

/// The scheme and the host (with its port) of an origin or an `APP_URL`.
fn origin(app_url: &str) -> (String, String) {
    let (scheme, rest) = match app_url.split_once("://") {
        Some((scheme @ ("http" | "https"), rest)) => (scheme, rest),
        _ => ("http", "localhost"),
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = if host.is_empty() { "localhost" } else { host };
    (scheme.to_owned(), host.to_owned())
}

fn header_value(name: &str, value: &str) -> HeaderValue {
    HeaderValue::try_from(value)
        .unwrap_or_else(|_| panic!("{value:?} is not a value of the header {name}"))
}

impl TestResponse {
    /// A header's value; the name is case-insensitive. The first one when the header repeats.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The body as text, with invalid UTF-8 replaced.
    #[must_use]
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// The body as JSON.
    ///
    /// # Panics
    ///
    /// Panics when the body is not JSON.
    #[must_use]
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| {
            panic!(
                "the response body is not JSON ({error}): status {}, body {}",
                self.status,
                self.text()
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_origin_of_an_app_url_is_its_scheme_and_its_host_with_the_port() {
        assert_eq!(
            origin("http://localhost:8000"),
            ("http".to_owned(), "localhost:8000".to_owned())
        );
        assert_eq!(
            origin("https://brand-b.localhost:8443/shop?x=1"),
            ("https".to_owned(), "brand-b.localhost:8443".to_owned())
        );
        assert_eq!(
            origin("ftp://lab.test"),
            ("http".to_owned(), "localhost".to_owned())
        );
        assert_eq!(origin(""), ("http".to_owned(), "localhost".to_owned()));
    }

    #[test]
    fn a_response_reads_its_headers_without_regard_to_case_and_its_body_as_text_or_json() {
        let response = TestResponse {
            status: 201,
            headers: vec![
                ("content-type".to_owned(), "application/json".to_owned()),
                ("set-cookie".to_owned(), "a=1".to_owned()),
                ("set-cookie".to_owned(), "b=2".to_owned()),
            ],
            body: br#"{"ok":true}"#.to_vec(),
        };

        assert_eq!(response.header("Content-Type"), Some("application/json"));
        assert_eq!(response.header("SET-COOKIE"), Some("a=1"));
        assert_eq!(response.header("location"), None);
        assert_eq!(response.text(), r#"{"ok":true}"#);
        assert_eq!(response.json(), serde_json::json!({ "ok": true }));
    }

    #[test]
    #[should_panic(expected = "the response body is not JSON")]
    fn a_body_that_is_not_json_panics() {
        let response = TestResponse {
            status: 200,
            headers: Vec::new(),
            body: b"pong".to_vec(),
        };

        let _ = response.json();
    }
}
