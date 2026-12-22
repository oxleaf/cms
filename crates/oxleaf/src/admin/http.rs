//! `AdminHttp`: the routes R1 to R7 under `/admin`, in one route file without a middleware group,
//! inside the route domain of the admin's host and behind `AdminOrigin`.
//!
//! | # | Route | Answer |
//! |---|---|---|
//! | R1 | `GET /admin/_static/{*path}` | A file of the bundle |
//! | R2 | `POST /admin/api/actions/{wire_name}` | One action, dispatched as the session's user |
//! | R3 | `POST /admin/api/reads/{name}` | One read operation |
//! | R4 | `POST /admin/api/screens/{screen}` | A screen's props |
//! | R5 | `POST /admin/api/session/{op}` | The session operations outside the dispatcher |
//! | R6 | any other method or path under `/admin/api/` | 404 with the JSON error body |
//! | R7 | `GET /admin` and `GET /admin/{*path}` | The shell document |
//!
//! No framework session, cookie encryption or CSRF token is involved: the defence against
//! cross-site requests is the `Origin` check of the JSON endpoints with the session cookie's
//! `SameSite=Lax` and host-only form.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use laravel::auth::Authenticate;
use laravel::axum::Extension;
use laravel::axum::body::Bytes;
use laravel::axum::http::Uri;
use laravel::hash::Password;
use laravel::http::{Method, Middleware, Next, Request, Response, header};
use laravel::rate_limit::{self, Limit};
use serde_json::{Map, Value, json};

use super::bundle::{AdminBundle, BundleFacts, short_hash};
use super::faults::{self, Failure};
use super::loaders::{self, LoadCx, Loaded};
use super::screens::{self, Screen};
use super::shell;
use crate::action::{Dispatcher, Error, ErrorData, ErrorKind, Principal, ReadRegistry, Runtime};
use crate::auth::session::{COOKIE, as_signed_in, cleared_cookie};
use crate::auth::{AdminSessions, CurrentUser, InvitationState, SignIn, UiStateSet};
use crate::site::AdminOrigin;

/// The response header that carries the admin version.
const VERSION_HEADER: &str = "x-oxleaf-admin-version";

/// What the admin's routes share, built once when the app registers them.
pub(crate) struct AdminState {
    pub(crate) bundle: AdminBundle,
    pub(crate) facts: BundleFacts,
    /// `<bundle version>.<schema version>`.
    pub(crate) admin_version: String,
    pub(crate) admin_origin: String,
    pub(crate) poll_interval_ms: u32,
    /// The registered extensions' namespaces with their resources' names.
    pub(crate) resources: Vec<(&'static str, Vec<&'static str>)>,
}

impl AdminState {
    pub(crate) fn new(
        bundle: AdminBundle,
        schema_json: &str,
        admin_origin: &str,
        poll_interval_ms: u32,
        resources: Vec<(&'static str, Vec<&'static str>)>,
    ) -> AdminState {
        let facts = BundleFacts::of(&bundle);
        let bundle_version = facts.version.clone().unwrap_or_else(|| "0".repeat(16));
        let admin_version = format!("{bundle_version}.{}", short_hash(schema_json.as_bytes()));
        AdminState {
            bundle,
            facts,
            admin_version,
            admin_origin: admin_origin.to_owned(),
            poll_interval_ms,
            resources,
        }
    }

    fn namespaces(&self) -> Vec<&'static str> {
        self.resources
            .iter()
            .map(|(namespace, _)| *namespace)
            .collect()
    }
}

/// Registers the state and the routes R1 to R7.
pub(crate) fn register(app: &mut laravel::container::Registrar, state: AdminState) {
    if !state.facts.version.is_some() {
        tracing::error!(target: "oxleaf", "{}", shell::NOT_BUILT);
    }
    let admin_origin = state.admin_origin.clone();
    app.instance_as::<AdminState>(Arc::new(state));
    app.routing().routes(move |router| {
        crate::site::admin_routes(router, &admin_origin, |router| {
            router.middleware(AdminOrigin).group(routes);
        });
    });
}

fn routes(router: &mut laravel::routing::Router) {
    router.get("/admin/_static/{*path}", static_file);
    router
        .middleware(crate::editorial::CatchUpSchedules)
        .group(admin_routes);
}

fn admin_routes(router: &mut laravel::routing::Router) {
    router
        .any("/admin/api/actions/{wire_name}", action)
        .middleware((Front::data(true), Authenticate::via::<AdminSessions>()));
    router
        .any("/admin/api/reads/{name}", read)
        .middleware((Front::data(true), Authenticate::via::<AdminSessions>()));
    router
        .any("/admin/api/screens/{screen}", screen)
        .middleware(Front::data(false));
    router
        .any("/admin/api/session/{op}", session)
        .middleware(Front::data(false));
    router.any("/admin/api/{*path}", api_not_found);
    router.get("/admin", document).middleware(Front::document());
    router
        .get("/admin/{*path}", document)
        .middleware(Front::document());
}

/// The admin's state, from the app context.
async fn state() -> Result<Arc<AdminState>, Error> {
    laravel::resolve::<AdminState>()
        .await
        .map(Into::into)
        .map_err(|_| Error::internal())
}

/// Who sent a request: the session's user, if any, and the client's network (an IPv4 address or an
/// IPv6 `/64`). The front middleware puts it in every request of the routes it guards.
#[derive(Clone, Debug)]
pub(crate) struct Caller {
    user: Option<CurrentUser>,
    network: String,
}

/// The session's user, handed from the front middleware to `AdminSessions`, which takes it from
/// the request instead of resolving the session again.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ResolvedSession(pub(crate) CurrentUser);

/// The front middleware of the admin's routes. For the JSON endpoints: any method but `POST` is
/// R6's 404; then the `Origin` check; then the `Content-Type`; then the session, which answers a
/// guest with 401 where the route needs a session. For documents: the session, if any; the handler
/// decides between the page and a redirect.
#[derive(Clone, Copy, Debug)]
struct Front {
    data: bool,
    required: bool,
}

impl Front {
    const fn data(required: bool) -> Front {
        Front {
            data: true,
            required,
        }
    }

    const fn document() -> Front {
        Front {
            data: false,
            required: false,
        }
    }
}

impl Middleware for Front {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let state = match state().await {
            Ok(state) => state,
            Err(error) => return Ok(crate::install::error_response(&error)),
        };
        if self.data {
            if *request.method() != Method::POST {
                return Ok(error_json(&state, &route_not_found(request.path()).into()));
            }
            let has_cookie = request.cookie(COOKIE).is_some();
            let origin = request.header(header::ORIGIN);
            if (has_cookie || origin.is_some())
                && crate::auth::check_origin(&Method::POST, origin, &state.admin_origin).is_err()
            {
                return Ok(error_json(&state, &origin_denied().into()));
            }
            let json = request
                .header(header::CONTENT_TYPE)
                .and_then(|value| value.split(';').next())
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"));
            if !json {
                return Ok(error_json(
                    &state,
                    &Error::invalid_input(
                        "",
                        "content_type",
                        "The body must be JSON with Content-Type: application/json.",
                    )
                    .into(),
                ));
            }
        }
        let user = match crate::auth::authenticate(&request).await {
            Ok(current) => Some(current),
            Err(error) if error.kind == ErrorKind::Unauthenticated => None,
            Err(error) => {
                return Ok(if self.data {
                    error_json(&state, &error.into())
                } else {
                    crate::install::error_response(&error)
                });
            }
        };
        if self.required && user.is_none() {
            return Ok(error_json(
                &state,
                &crate::auth::session::no_session().into(),
            ));
        }
        let network = request.ip_network();
        if let Some(current) = user {
            request.extensions_mut().insert(ResolvedSession(current));
        }
        request.extensions_mut().insert(Caller { user, network });
        Ok(next.run(request).await)
    }
}

/// R1.
async fn static_file(request: Request) -> Response {
    match state().await {
        Ok(state) => super::statics::serve(&state.bundle, &request),
        Err(error) => crate::install::error_response(&error),
    }
}

/// R6, and every method but `POST` on R2 to R5.
async fn api_not_found(uri: Uri) -> Response {
    match state().await {
        Ok(state) => error_json(&state, &route_not_found(uri.path()).into()),
        Err(error) => crate::install::error_response(&error),
    }
}

fn route_not_found(path: &str) -> Error {
    Error::not_found("route", path.to_owned())
}

fn origin_denied() -> Error {
    Error::new(
        ErrorKind::PermissionDenied,
        "The request's Origin header is not the admin origin.",
        ErrorData::PermissionDenied {
            permission: None,
            site: None,
            reason: Some("origin".to_owned()),
        },
    )
}

/// The last path segment of a route under `/admin/api/<family>/`.
fn last_segment(uri: &Uri) -> String {
    uri.path().rsplit('/').next().unwrap_or_default().to_owned()
}

/// The body as one JSON object; an empty body is `{}`.
fn body_object(bytes: &[u8]) -> Result<Value, Error> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(json!({}));
    }
    match serde_json::from_slice::<Value>(bytes) {
        Ok(value @ Value::Object(_)) => Ok(value),
        Ok(_) => Err(Error::invalid_input(
            "",
            "type",
            "The body must be one JSON object.",
        )),
        Err(error) => Err(Error::invalid_input(
            "",
            "json",
            format!("The body is not valid JSON: {error}"),
        )),
    }
}

/// A JSON success: `{ "data": … }` with status 200.
fn data_json(state: &AdminState, data: Value) -> Response {
    json_response(state, 200, &json!({ "data": data }))
}

/// A JSON failure: exactly `Error::to_json()`, with the error kind's status or a fault's.
fn error_json(state: &AdminState, failure: &Failure) -> Response {
    failure.error.report_cause();
    let error = failure.error.clone().concealed();
    json_response(state, failure.status, &error.to_json())
}

fn json_response(state: &AdminState, status: u16, body: &Value) -> Response {
    Response::new(body.to_string())
        .with_status(status)
        .with_header(header::CONTENT_TYPE, "application/json")
        .with_header(header::CACHE_CONTROL, "no-store")
        .with_header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .with_header(VERSION_HEADER, state.admin_version.as_str())
}

/// The signed-in user of a request the front middleware let through with a session.
fn signed_in(caller: &Caller) -> Result<CurrentUser, Failure> {
    caller
        .user
        .ok_or_else(|| crate::auth::session::no_session().into())
}

/// R2.
async fn action(Extension(caller): Extension<Caller>, uri: Uri, body: Bytes) -> Response {
    let Ok(state) = state().await else {
        return crate::install::error_response(&Error::internal());
    };
    let wire_name = last_segment(&uri);
    let outcome = async {
        let current = signed_in(&caller)?;
        let input = body_object(&body)?;
        let target = match wire_name.as_str() {
            "leaf_create" | "leaf_update" => Some("leaf.save"),
            "leaf_translate" => Some("translate"),
            _ => None,
        };
        if let Some(target) = target {
            faults::apply(target).await?;
        }
        let dispatcher = laravel::resolve::<Dispatcher>()
            .await
            .map_err(|_| Failure::from(Error::internal()))?;
        let principal = Principal::admin(current.user);
        as_signed_in(
            current,
            dispatcher.dispatch_json(&principal, &wire_name, input),
        )
        .await
        .map_err(Failure::from)
    };
    match outcome.await {
        Ok(data) => data_json(&state, data),
        Err(failure) => error_json(&state, &failure),
    }
}

/// R3.
async fn read(Extension(caller): Extension<Caller>, uri: Uri, body: Bytes) -> Response {
    let Ok(state) = state().await else {
        return crate::install::error_response(&Error::internal());
    };
    let name = last_segment(&uri);
    let outcome = async {
        let current = signed_in(&caller)?;
        let input = body_object(&body)?;
        let target = match name.as_str() {
            "tree_list" if input.get("parent").is_some_and(|parent| !parent.is_null()) => {
                Some("tree.children")
            }
            "leaf_search" => Some("search"),
            "asset_list"
                if input
                    .get("q")
                    .and_then(Value::as_str)
                    .is_some_and(|q| !q.trim().is_empty()) =>
            {
                Some("search")
            }
            _ => None,
        };
        if let Some(target) = target {
            faults::apply(target).await?;
        }
        let principal = Principal::admin(current.user);
        let run = async {
            if name == super::refs::NAME {
                let runtime = laravel::resolve::<Runtime>()
                    .await
                    .map_err(|_| Error::internal())?;
                return super::refs::run(&runtime, &principal, input).await;
            }
            if name == super::describe::DESCRIBE || name == super::describe::AUDIT_ACTORS {
                let runtime = laravel::resolve::<Runtime>()
                    .await
                    .map_err(|_| Error::internal())?;
                if input.as_object().is_some_and(|object| !object.is_empty()) {
                    return Err(Error::invalid_input(
                        "",
                        "unknown_field",
                        format!("{name} takes no input."),
                    ));
                }
                return if name == super::describe::DESCRIBE {
                    super::describe::run_describe(&runtime, &principal, current.user).await
                } else {
                    super::describe::run_audit_actors(&runtime, &principal).await
                };
            }
            let reads = laravel::resolve::<ReadRegistry>()
                .await
                .map_err(|_| Error::internal())?;
            reads.run_json(&principal, &name, input).await
        };
        as_signed_in(current, run).await.map_err(Failure::from)
    };
    match outcome.await {
        Ok(data) => data_json(&state, data),
        Err(failure) => error_json(&state, &failure),
    }
}

/// The parameters, the query and the props of a screen request.
type ScreenParts = (
    BTreeMap<String, String>,
    BTreeMap<String, String>,
    Option<Vec<String>>,
);

/// The parts of a screen request: its parameters, its query and the props it asks for.
fn screen_request(body: &Value) -> ScreenParts {
    let strings = |value: Option<&Value>| -> BTreeMap<String, String> {
        value
            .and_then(Value::as_object)
            .map(|object| {
                object
                    .iter()
                    .filter_map(|(key, value)| match value {
                        Value::String(text) => Some((key.clone(), text.clone())),
                        Value::Number(number) => Some((key.clone(), number.to_string())),
                        Value::Bool(flag) => Some((key.clone(), flag.to_string())),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let only = body.get("only").and_then(Value::as_array).map(|names| {
        names
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    });
    (
        strings(body.get("params")),
        strings(body.get("query")),
        only,
    )
}

/// The context of a loader for a signed-in user.
async fn load_cx(current: CurrentUser) -> Result<LoadCx, Error> {
    Ok(LoadCx {
        principal: Principal::admin(current.user),
        current,
        reads: laravel::resolve::<ReadRegistry>()
            .await
            .map_err(|_| Error::internal())?
            .into(),
        runtime: laravel::resolve::<Runtime>()
            .await
            .map_err(|_| Error::internal())?
            .into(),
        summary: tokio::sync::OnceCell::new(),
    })
}

/// R4: a screen's props, or where to go instead.
async fn screen(Extension(caller): Extension<Caller>, uri: Uri, body: Bytes) -> Response {
    let Ok(state) = state().await else {
        return crate::install::error_response(&Error::internal());
    };
    let name = last_segment(&uri);
    let outcome = async {
        let body = body_object(&body)?;
        let Some(screen) = screens::by_name(&name) else {
            return Err(Error::not_found("screen", name.clone()).into());
        };
        if screen.name == "not_found" {
            return Err(Error::not_found("screen", name.clone()).into());
        }
        let (params, query, only) = screen_request(&body);
        if screen.public {
            return Ok(Loaded::View {
                view: screen.name.to_owned(),
                props: Map::new(),
            });
        }
        let current = signed_in(&caller)?;
        let cx = load_cx(current).await?;
        let request = loaders::Request {
            screen,
            params: &params,
            query: &query,
            only: only.as_deref(),
        };
        as_signed_in(current, loaders::load(&cx, &request)).await
    };
    match outcome.await {
        Ok(Loaded::View { view, props }) => {
            data_json(&state, json!({ "screen": view, "props": props }))
        }
        Ok(Loaded::Redirect { to, replace }) => {
            data_json(&state, json!({ "redirect": to, "replace": replace }))
        }
        Err(failure) => error_json(&state, &failure),
    }
}

/// The key of the per-address limit on the two session operations that check a password.
fn sign_in_bucket(network: &str) -> String {
    format!("oxleaf:sign_in_ip:{network}")
}

/// At most 30 password checks per minute and client address, over sign-in and reauth together. The
/// addresses of one IPv6 `/64` network count as one.
async fn address_limit(network: &str) -> Result<(), Error> {
    match rate_limit::attempt(&sign_in_bucket(network), Limit::per_minute(30)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(over)) => {
            let seconds = whole_seconds_up(*over.retry_after());
            Err(Error::new(
                ErrorKind::RateLimited,
                format!("Too many sign-in attempts from this address; try again in {seconds} s."),
                ErrorData::RateLimited {
                    retry_after_seconds: seconds,
                },
            ))
        }
        Err(cause) => {
            laravel::report(laravel::Error::msg(format!(
                "oxleaf: the sign-in limit could not be counted: {cause:#}"
            )));
            Err(Error::new(
                ErrorKind::Unavailable,
                "The sign-in limit could not be counted.",
                ErrorData::None,
            ))
        }
    }
}

fn whole_seconds_up(duration: Duration) -> u32 {
    u32::try_from(duration.as_nanos().div_ceil(1_000_000_000))
        .unwrap_or(u32::MAX)
        .max(1)
}

/// A required string member of a session operation's body.
fn member<'a>(body: &'a Value, name: &str) -> Result<&'a str, Error> {
    body.get(name).and_then(Value::as_str).ok_or_else(|| {
        Error::invalid_input(
            &format!("/{name}"),
            "required",
            format!("{name} is required and must be a string."),
        )
    })
}

/// The session context of a user's session: the output of `session_get`.
async fn context_of(current: CurrentUser) -> Result<Value, Error> {
    let reads = laravel::resolve::<ReadRegistry>()
        .await
        .map_err(|_| Error::internal())?;
    as_signed_in(
        current,
        reads.run_json(&Principal::admin(current.user), "session_get", json!({})),
    )
    .await
}

/// What a session operation answers: its data, and a cookie to set.
struct SessionAnswer {
    data: Value,
    cookie: Option<String>,
}

impl SessionAnswer {
    fn data(data: Value) -> SessionAnswer {
        SessionAnswer { data, cookie: None }
    }
}

/// R5.
async fn session(Extension(caller): Extension<Caller>, uri: Uri, body: Bytes) -> Response {
    let Ok(state) = state().await else {
        return crate::install::error_response(&Error::internal());
    };
    let op = last_segment(&uri);
    let outcome: Result<SessionAnswer, Failure> = async {
        let body = body_object(&body)?;
        match op.as_str() {
            "sign-in" | "reauth" => {
                address_limit(&caller.network).await?;
                let input = SignIn {
                    email: member(&body, "email")?.to_owned(),
                    password: Password::from(member(&body, "password")?),
                };
                let started = if op == "sign-in" {
                    crate::auth::sign_in(input).await?
                } else {
                    crate::auth::session_reauth(input).await?
                };
                let ctx = context_of(CurrentUser {
                    user: started.user,
                    session: started.session,
                })
                .await?;
                Ok(SessionAnswer {
                    data: json!({ "ctx": ctx }),
                    cookie: Some(started.cookie),
                })
            }
            "sign-out" => {
                let current = signed_in(&caller)?;
                crate::auth::sign_out(current.session).await?;
                Ok(SessionAnswer {
                    data: json!({}),
                    cookie: Some(cleared_cookie(&state.admin_origin)),
                })
            }
            "password-forgot" => {
                crate::auth::password_forgot(member(&body, "email")?).await?;
                Ok(SessionAnswer::data(json!({})))
            }
            "password-reset-check" => {
                let pending = crate::auth::password_reset_check(member(&body, "token")?).await?;
                Ok(SessionAnswer::data(json!({
                    "token_state": if pending { "pending" } else { "invalid" }
                })))
            }
            "password-reset" => {
                crate::auth::password_reset(
                    member(&body, "token")?,
                    Password::from(member(&body, "password")?),
                )
                .await?;
                Ok(SessionAnswer::data(json!({})))
            }
            "invitation-check" => {
                let state = crate::auth::invitation_check(member(&body, "token")?).await?;
                Ok(SessionAnswer::data(match state {
                    InvitationState::Pending { email, .. } => {
                        json!({ "token_state": "pending", "email": email })
                    }
                    InvitationState::Expired => json!({ "token_state": "expired" }),
                    InvitationState::Invalid => json!({ "token_state": "invalid" }),
                }))
            }
            "invitation-accept" => {
                let started = crate::auth::invitation_accept(
                    member(&body, "token")?,
                    Password::from(member(&body, "password")?),
                )
                .await?;
                let ctx = context_of(CurrentUser {
                    user: started.user,
                    session: started.session,
                })
                .await?;
                Ok(SessionAnswer {
                    data: json!({ "ctx": ctx }),
                    cookie: Some(started.cookie),
                })
            }
            "ui-state" => {
                let current = signed_in(&caller)?;
                let input: UiStateSet = serde_json::from_value(body).map_err(|error| {
                    Error::invalid_input(
                        "",
                        "type",
                        format!("The UI state does not decode: {error}"),
                    )
                })?;
                crate::auth::ui_state_set(&current, input).await?;
                Ok(SessionAnswer::data(json!({})))
            }
            _ => Err(Error::not_found("session operation", op.clone()).into()),
        }
    }
    .await;
    match outcome {
        Ok(answer) => {
            let response = data_json(&state, answer.data);
            match answer.cookie {
                Some(cookie) => response.with_header(header::SET_COOKIE, cookie),
                None => response,
            }
        }
        Err(failure) => error_json(&state, &failure),
    }
}

/// The client hint a document asks the browser for, so a `system` theme paints right at once.
const COLOR_SCHEME_HINT: &str = "Sec-CH-Prefers-Color-Scheme";

/// R7: the shell document of a screen. Every answer asks for the colour scheme hint and varies
/// with it.
async fn document(request: Request) -> Response {
    let prefs = Prefs::of(&request);
    let caller = request.extension::<Caller>().cloned();
    let response = match caller {
        Some(caller) => document_for(caller, request.uri(), prefs).await,
        None => crate::install::error_response(&Error::internal()),
    };
    response
        .with_header("accept-ch", COLOR_SCHEME_HINT)
        .with_header(header::VARY, COLOR_SCHEME_HINT)
}

/// What a document request says about the browser: its preferred admin language and colour
/// scheme. A session's own settings win over both.
#[derive(Clone, Copy, Debug)]
struct Prefs {
    language: &'static str,
    scheme: &'static str,
}

impl Prefs {
    fn of(request: &Request) -> Prefs {
        Prefs {
            language: accept_language(request.header(header::ACCEPT_LANGUAGE)),
            scheme: color_scheme(request.header(COLOR_SCHEME_HINT)),
        }
    }
}

/// The admin language an `Accept-Language` header asks for: among the ranges whose primary subtag
/// is `en` or `nl`, the one with the highest quality value, the earlier one on a tie; English
/// otherwise.
fn accept_language(header: Option<&str>) -> &'static str {
    let mut best: Option<(&'static str, f32)> = None;
    for range in header.unwrap_or_default().split(',') {
        let mut parts = range.split(';');
        let tag = parts.next().unwrap_or_default().trim();
        let primary = tag.split('-').next().unwrap_or_default();
        let language = if primary.eq_ignore_ascii_case("nl") {
            "nl"
        } else if primary.eq_ignore_ascii_case("en") {
            "en"
        } else {
            continue;
        };
        let quality = parts
            .filter_map(|parameter| {
                let (name, value) = parameter.split_once('=')?;
                name.trim()
                    .eq_ignore_ascii_case("q")
                    .then(|| value.trim().parse::<f32>().ok())
                    .flatten()
            })
            .next()
            .unwrap_or(1.0);
        if quality <= 0.0 {
            continue;
        }
        if best.is_none_or(|(_, highest)| quality > highest) {
            best = Some((language, quality));
        }
    }
    best.map_or("en", |(language, _)| language)
}

/// The colour scheme a `Sec-CH-Prefers-Color-Scheme` header reports: `dark` or `light`, and
/// `light` for anything else. The value may arrive as a quoted structured-field string.
fn color_scheme(header: Option<&str>) -> &'static str {
    match header.map(|value| value.trim().trim_matches('"')) {
        Some(value) if value.eq_ignore_ascii_case("dark") => "dark",
        _ => "light",
    }
}

async fn document_for(caller: Caller, uri: &Uri, prefs: Prefs) -> Response {
    let Ok(state) = state().await else {
        return crate::install::error_response(&Error::internal());
    };
    if state.facts.version.is_none() {
        return shell::not_built();
    }
    let path = uri.path().strip_prefix("/admin").unwrap_or_default();
    let namespaces = state.namespaces();
    let matched = screens::match_path(path, &namespaces);
    let query = screens::parse_query(uri.query());

    if let Some(matched) = &matched
        && matched.screen.public
    {
        if caller.user.is_some() && matched.screen.name == "auth.login" {
            return redirect("/admin");
        }
        let page = json!({
            "status": 200,
            "screen": matched.screen.name,
            "view": matched.screen.name,
            "params": matched.params,
            "query": query,
            "props": {},
        });
        return render(&state, 200, None, prefs, page).await;
    }

    let Some(current) = caller.user else {
        let target = match uri.query() {
            Some(query) => format!("{}?{query}", uri.path()),
            None => uri.path().to_owned(),
        };
        return redirect(&format!("/admin/login?redirect={}", encode(&target)));
    };

    let Some(matched) = matched else {
        let page = error_page(404, None, "not_found");
        return render(&state, 404, Some(current), prefs, page).await;
    };
    let screen: &'static Screen = matched.screen;
    let outcome = async {
        let cx = load_cx(current).await?;
        let request = loaders::Request {
            screen,
            params: &matched.params,
            query: &query,
            only: None,
        };
        as_signed_in(current, loaders::load(&cx, &request)).await
    };
    match outcome.await {
        Ok(Loaded::Redirect { to, .. }) => redirect(&to),
        Ok(Loaded::View { view, props }) => {
            let page = json!({
                "status": 200,
                "screen": screen.name,
                "view": view,
                "params": matched.params,
                "query": query,
                "props": props,
            });
            render(&state, 200, Some(current), prefs, page).await
        }
        Err(failure) => {
            failure.error.report_cause();
            let error = failure.error.clone().concealed();
            let page = error_page(failure.status, Some(screen.name), error.kind.wire());
            render(&state, failure.status, Some(current), prefs, page).await
        }
    }
}

fn error_page(status: u16, screen: Option<&str>, kind: &str) -> Value {
    json!({ "status": status, "screen": screen, "error": { "kind": kind } })
}

/// The shell with the boot payload of the request's session. With a session the user's admin
/// language and theme apply; without one the browser's preferences of `prefs`.
async fn render(
    state: &AdminState,
    status: u16,
    current: Option<CurrentUser>,
    prefs: Prefs,
    page: Value,
) -> Response {
    let session = match current {
        Some(current) => context_of(current).await.unwrap_or(Value::Null),
        None => Value::Null,
    };
    let language = match session["user"]["admin_language"].as_str() {
        Some("nl") => "nl",
        Some(_) => "en",
        None => prefs.language,
    };
    let theme = match session["user"]["theme"].as_str() {
        Some("light") => "light",
        Some("dark") => "dark",
        _ => "system",
    };
    let boot = json!({
        "admin_version": state.admin_version,
        "language": language,
        "theme": theme,
        "poll_interval_ms": state.poll_interval_ms,
        "session": session,
        "page": page,
    });
    let data_theme = if theme == "system" {
        prefs.scheme
    } else {
        theme
    };
    shell::document(&state.facts, status, language, data_theme, &boot)
}

/// A 302 to an admin path; a document request is never answered 303.
fn redirect(to: &str) -> Response {
    Response::new("")
        .with_status(302)
        .with_header(header::LOCATION, to)
        .with_header(header::CACHE_CONTROL, "no-store")
}

/// Percent-encodes everything but the unreserved characters of RFC 3986.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

impl AdminSessions {
    /// The session the admin's front middleware resolved for this request, if any.
    pub(crate) fn resolved(request: &Request) -> Option<CurrentUser> {
        request
            .extension::<ResolvedSession>()
            .map(|resolved| resolved.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_redirect_target_is_percent_encoded() {
        assert_eq!(
            encode("/admin/sites/demo-en/leaves/x?tab=seo"),
            "%2Fadmin%2Fsites%2Fdemo-en%2Fleaves%2Fx%3Ftab%3Dseo"
        );
    }
}
