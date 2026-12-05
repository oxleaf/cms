//! `AgentTokenAuth`: the route middleware of `/mcp` that turns a bearer token into a principal
//! (docs/spec/actions.md 12.4).

use laravel::http::{Middleware, Next, Request, Response, header};

use crate::action::{Error, ErrorKind, Principal};

/// The principal of an MCP request, as `AgentTokenAuth` puts it into the request's extensions:
/// `Principal::mcp(token, owner)`. `McpServer` reads it from the request's `Parts`.
#[derive(Clone, Debug)]
pub(crate) struct McpPrincipal(pub(crate) Principal);

/// The route middleware of `/mcp` that authenticates an agent token (actions.md 12.4).
///
/// A request authenticates with `Authorization: Bearer <agent token secret>` and nothing else: a
/// token in the query string, the body or a cookie is never read, and an admin session cookie
/// does not authenticate. The secret goes to `oxleaf::auth::authenticate_token`. A missing
/// header, another scheme, an unknown secret, an expired or revoked token and a token whose owner
/// is not `active` all get the same answer: 401, `WWW-Authenticate: Bearer`, and the body
/// `Error::to_json()` with kind `unauthenticated`. The 401 carries no `resource_metadata`: the
/// beta has no OAuth (TC-ACTIONS-08).
///
/// On success it puts `Principal::mcp(token, owner)` into the request and the request continues.
/// The principal is resolved for every request; nothing about a caller is kept between requests.
#[derive(Clone, Copy, Default, Debug)]
pub struct AgentTokenAuth;

impl Middleware for AgentTokenAuth {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let Some(secret) = request.bearer_token().map(str::to_owned) else {
            return Ok(refusal(&crate::auth::token::unauthenticated()));
        };
        match crate::auth::authenticate_token(&secret).await {
            Ok(identity) => {
                request
                    .extensions_mut()
                    .insert(McpPrincipal(Principal::mcp(identity.token, identity.owner)));
                Ok(next.run(request).await)
            }
            // Every refusal is the one answer of 12.4, whatever its cause.
            Err(error) if error.kind == ErrorKind::Unauthenticated => {
                Ok(refusal(&crate::auth::token::unauthenticated()))
            }
            // The database failed: the error's own status and JSON form (actions.md 4.5).
            Err(error) => Ok(error_response(&error)),
        }
    }
}

/// The answer to a request that does not authenticate: 401 with `WWW-Authenticate: Bearer`.
fn refusal(error: &Error) -> Response {
    error_response(error).with_header(header::WWW_AUTHENTICATE, "Bearer")
}

/// An error that Oxleaf answers on `/mcp` before `rmcp` runs: the kind's HTTP status and the body
/// `Error::to_json()` as `application/json` (actions.md 4.5).
pub(crate) fn error_response(error: &Error) -> Response {
    Response::new(error.to_json().to_string())
        .with_status(error.kind.http_status())
        .with_header(header::CONTENT_TYPE, "application/json")
}
