//! `PropsJsonRenderer`: the kit's renderer, whose response body is the props as JSON.

#![allow(
    clippy::result_large_err,
    reason = "the renderer returns oxleaf::Error, as the trait says"
)]

use std::sync::{Arc, Mutex, PoisonError};

use laravel::http::{Response, header};
use serde::Serialize;

use crate::action::{Error, ErrorData, ErrorKind};
use crate::delivery::{
    BoxFuture, LeafProps, NotFoundProps, PageBinding, PreviewMode, RenderContext, Renderer,
};

/// The header that names the page a response rendered.
pub const PAGE_HEADER: &str = "x-test-page";

/// A renderer that answers the props as JSON, with the page it rendered in the header
/// `X-Test-Page`: what the core is tested with, without an adapter. The default renderer of every
/// app the kit builds.
///
/// ```ignore
/// let renderer = PropsJsonRenderer::new().autosave_reload();
/// let validations = renderer.validations();
/// let app = TestApp::builder().configure(configure).renderer(renderer).build().await;
/// assert_eq!(validations.calls().len(), 1);
/// ```
#[derive(Clone, Debug)]
pub struct PropsJsonRenderer {
    mode: PreviewMode,
    refuse: Option<String>,
    fail_render: bool,
    headers: Vec<(String, String)>,
    head_page: bool,
    validations: Validations,
}

/// One call of `validate`: the bindings and the not-found page.
pub type Validation = (Vec<PageBinding>, Option<String>);

/// The calls of a renderer's `validate`, oldest first: each with its bindings and its not-found
/// page. Shared with the renderer it came from.
#[derive(Clone, Debug, Default)]
pub struct Validations {
    calls: Arc<Mutex<Vec<Validation>>>,
}

impl Validations {
    /// Every call so far.
    #[must_use]
    pub fn calls(&self) -> Vec<Validation> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Default for PropsJsonRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl PropsJsonRenderer {
    /// Client-merge preview, validation passes, every render succeeds.
    #[must_use]
    pub fn new() -> Self {
        PropsJsonRenderer {
            mode: PreviewMode::ClientMerge,
            refuse: None,
            fail_render: false,
            headers: Vec::new(),
            head_page: false,
            validations: Validations::default(),
        }
    }

    /// Autosave-reload preview.
    #[must_use]
    pub fn autosave_reload(mut self) -> Self {
        self.mode = PreviewMode::AutosaveReload;
        self
    }

    /// `validate` fails with this message.
    #[must_use]
    pub fn failing_validate(mut self, message: &str) -> Self {
        self.refuse = Some(message.to_owned());
        self
    }

    /// `render` and `render_not_found` return an error.
    #[must_use]
    pub fn failing_render(mut self) -> Self {
        self.fail_render = true;
        self
    }

    /// A further header on every response.
    #[must_use]
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// The body is an HTML document whose head is the framework's head of the request, instead of
    /// the props.
    #[must_use]
    pub fn head_page(mut self) -> Self {
        self.head_page = true;
        self
    }

    /// The record of the calls of `validate`.
    #[must_use]
    pub fn validations(&self) -> Validations {
        self.validations.clone()
    }

    fn respond(&self, page: &str, props: &impl Serialize, status: u16) -> Result<Response, Error> {
        if self.fail_render {
            return Err(internal("the test renderer was told to fail"));
        }
        let response = if self.head_page {
            let head = laravel::head::render()
                .map_err(|error| internal(&format!("the head does not render: {error}")))?;
            Response::new(format!(
                "<!DOCTYPE html><html><head>{}</head><body></body></html>",
                head.as_str()
            ))
            .with_header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        } else {
            let body = serde_json::to_string(props)
                .map_err(|error| internal(&format!("the props do not serialize: {error}")))?;
            Response::new(body).with_header(header::CONTENT_TYPE, "application/json")
        };
        let mut response = response
            .with_status(status)
            .with_header(PAGE_HEADER, page.to_owned());
        for (name, value) in &self.headers {
            response = response.with_header(name.as_str(), value.clone());
        }
        Ok(response)
    }
}

impl Renderer for PropsJsonRenderer {
    fn name(&self) -> &'static str {
        "props-json"
    }

    fn preview_mode(&self) -> PreviewMode {
        self.mode
    }

    fn page_name(&self, content_type: &str, declared: Option<&str>) -> String {
        declared.unwrap_or(content_type).to_owned()
    }

    fn validate(&self, pages: &[PageBinding], not_found_page: Option<&str>) -> Result<(), Error> {
        self.validations
            .calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((pages.to_vec(), not_found_page.map(str::to_owned)));
        match &self.refuse {
            Some(message) => Err(internal(message)),
            None => Ok(()),
        }
    }

    fn render<'a>(
        &'a self,
        _cx: &'a RenderContext<'a>,
        page: &'a str,
        props: &'a LeafProps,
    ) -> BoxFuture<'a, Result<Response, Error>> {
        Box::pin(async move { self.respond(page, props, 200) })
    }

    fn render_not_found<'a>(
        &'a self,
        _cx: &'a RenderContext<'a>,
        page: &'a str,
        props: &'a NotFoundProps,
    ) -> BoxFuture<'a, Result<Response, Error>> {
        Box::pin(async move { self.respond(page, props, 404) })
    }
}

fn internal(message: &str) -> Error {
    Error::new(ErrorKind::Internal, message, ErrorData::None)
}
