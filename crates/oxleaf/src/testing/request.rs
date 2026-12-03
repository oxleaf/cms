//! Requests to a test's app (docs/spec/harness.md 4.3).
//!
//! A request goes to the app's router as a server would hand it over: through the kernel, the
//! global middleware, routing and error handling, without a socket. The kit sends nothing the
//! test did not ask for, apart from the `Host` header and the content headers of a body.

use std::net::{Ipv4Addr, SocketAddr};

use laravel::axum::body::Body;
use laravel::axum::extract::ConnectInfo;
use laravel::axum::http::{HeaderName, HeaderValue, Request, header};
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
    host: Option<String>,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

/// The response to a [`TestRequest`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TestResponse {
    pub status: u16,
    /// The headers in the order the app sent them, names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl<'a> TestRequest<'a> {
    pub(crate) fn new(app: &'a TestApp, method: &str, path: &str) -> Self {
        Self {
            app,
            method: method.to_owned(),
            path: path.to_owned(),
            host: None,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    /// Any `Host` header. Without it the request goes to the host of the app's `APP_URL`.
    pub fn host(mut self, host: &str) -> Self {
        self.host = Some(host.to_owned());
        self
    }

    /// A request header. A later value replaces an earlier one of the same name.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers
            .retain(|(existing, _)| !existing.eq_ignore_ascii_case(name));
        self.headers.push((name.to_owned(), value.to_owned()));
        self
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

    /// Sends the request and reads the whole response. It never follows a redirect.
    ///
    /// # Panics
    ///
    /// Panics when the method, the path, the host or a header is not valid HTTP, and when the
    /// response body fails part way.
    pub async fn send(self) -> TestResponse {
        let application = self.app.application();
        let (scheme, default_host) = origin(&application.config().app.url);
        let host = self.host.unwrap_or(default_host);
        let path = if self.path.starts_with('/') {
            self.path
        } else {
            format!("/{}", self.path)
        };
        let method = Method::from_bytes(self.method.as_bytes())
            .unwrap_or_else(|_| panic!("{:?} is not an HTTP method", self.method));

        let mut request = Request::builder()
            .method(method)
            .uri(format!("{scheme}://{host}{path}"))
            .body(Body::from(self.body.clone()))
            .unwrap_or_else(|error| {
                panic!("the request to {path} on {host} is not valid: {error}")
            });
        let headers = request.headers_mut();
        headers.insert(header::HOST, header_value("host", &host));
        if !self.body.is_empty() {
            headers.insert(header::CONTENT_LENGTH, HeaderValue::from(self.body.len()));
        }
        for (name, value) in &self.headers {
            let name = HeaderName::try_from(name.as_str())
                .unwrap_or_else(|_| panic!("{name:?} is not a header name"));
            headers.insert(name.clone(), header_value(name.as_str(), value));
        }
        // What a server adds for every connection: where the request came from.
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))));

        let mut router = application.clone().into_router();
        let response = match router.call(request).await {
            Ok(response) => response,
            Err(never) => match never {},
        };
        let (parts, body) = response.into_parts();
        let body = laravel::axum::body::to_bytes(body, usize::MAX)
            .await
            .unwrap_or_else(|error| panic!("the response body of {path} failed: {error}"));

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

/// The scheme and the host (with its port) of an `APP_URL`.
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
