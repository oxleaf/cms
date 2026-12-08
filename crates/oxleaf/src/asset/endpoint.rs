//! The upload endpoint: `PUT /__oxleaf/assets/upload/{upload}?expires=…&signature=…`.
//!
//! Every upload goes through it, whatever the disk: it validates the bytes before it stores them,
//! so nothing unvalidated is ever written under a live key, where it would be public at once. The
//! route has no middleware group (no session, no cookie, no CSRF check): the framework's signature
//! of the URL that `upload_url` answered is the authorization. It answers on every known host.
//!
//! The route carries its own limits in place of the framework's defaults: `LimitBody` at the
//! upload limit, so a `Content-Length` above it is answered 413 before the handler runs, and a
//! `Timeout` of 60 seconds plus one second per 100 KiB of the upload limit.
//!
//! The handler answers, in this order: 403 for a missing, wrong or expired signature; the status of
//! a fault for the target `asset.put` (test mode); 404 for an upload that does not exist; 400 when
//! the `Content-Type`, the `Content-Length` or the body's length is not the announced one; 422 with
//! the problem of the content validation; otherwise it stores the bytes at
//! `assets/{upload}/{filename}` and answers 204. A second `PUT` replaces the object. Every error
//! body is the error's JSON form.

use std::time::Duration;

use laravel::container::Registrar;
use laravel::http::middleware::{LimitBody, Timeout};
use laravel::http::{Request, Response};
use laravel::routing::Router;

use super::config::AssetSettings;
use super::upload::upload_row;
use super::{AssetStore, keys, validate_file};
use crate::action::{Error, ErrorData, ErrorKind, Runtime};
use crate::id::UploadId;
use crate::schema::{FieldPath, Problem, Tier};

/// The path of the endpoint, with its one parameter.
pub(crate) const PATH: &str = "/__oxleaf/assets/upload/{upload}";

/// Registers the endpoint's route from the `register` phase: without a middleware group, with the
/// body limit and the timeout that the upload limit gives.
///
/// The transform endpoint `GET /__oxleaf/assets/i/{signature}/{asset_id}/{spec}.{ext}` is
/// registered beside it, also without a middleware group, with its per-app count of running
/// generations.
pub(crate) fn register(app: &mut Registrar, max_upload_bytes: u64) {
    let body = LimitBody::bytes(usize::try_from(max_upload_bytes).unwrap_or(usize::MAX));
    let timeout = Timeout::after(time_limit(max_upload_bytes));
    app.instance(super::on_demand::Generations::default());
    app.routing().routes(move |router: &mut Router| {
        router.put(PATH, upload).middleware((body, timeout));
        router.get(super::on_demand::PATH, super::on_demand::transform);
    });
}

/// 60 seconds, plus one second per started 100 KiB of the upload limit.
fn time_limit(max_upload_bytes: u64) -> Duration {
    Duration::from_secs(60 + max_upload_bytes.div_ceil(100 * 1024))
}

/// The handler of `PUT /__oxleaf/assets/upload/{upload}`.
///
/// # Errors
///
/// None of its own: every answer, an error included, is a response.
pub(crate) async fn upload(request: Request) -> laravel::Result<Response> {
    Ok(match handle(&request).await {
        Ok(()) => Response::new("").with_status(204),
        Err(Answer::Error(error)) => crate::install::error_response(&error.concealed()),
        Err(Answer::Status(status)) => Response::new("").with_status(status),
    })
}

/// What the handler answers instead of storing.
enum Answer {
    /// The error, as its JSON form with its kind's status.
    Error(Error),
    /// A bare status: a fault of test mode.
    Status(u16),
}

impl From<Error> for Answer {
    fn from(error: Error) -> Answer {
        Answer::Error(error)
    }
}

async fn handle(request: &Request) -> Result<(), Answer> {
    if !request.has_valid_signature() {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "The upload URL is not valid or has expired.",
            ErrorData::PermissionDenied {
                permission: None,
                site: None,
                reason: None,
            },
        )
        .into());
    }
    if let Some(status) = fault().await {
        return Err(Answer::Status(status));
    }
    let not_found = || Error::not_found("upload", request.route("upload").unwrap_or_default());
    let Some(id) = request
        .route("upload")
        .and_then(|text| text.parse::<UploadId>().ok())
    else {
        return Err(not_found().into());
    };
    let runtime = laravel::resolve::<Runtime>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?;
    let Some(row) = upload_row(&runtime.reader.exec(), id).await? else {
        return Err(not_found().into());
    };
    let settings = laravel::resolve::<AssetSettings>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?;

    let invalid = |message: &str| Error::invalid_input("", "format", message);
    let Some(file_type) = settings.type_by_handle(&row.file_type) else {
        return Err(Error::validation_failed(vec![Problem::new(
            FieldPath::root().child("upload"),
            keys::TYPE_NOT_ALLOWED,
            Tier::Save,
        )])
        .into());
    };
    let content_type = request
        .header("content-type")
        .map(|value| value.split(';').next().unwrap_or_default().trim());
    if !content_type.is_some_and(|value| value.eq_ignore_ascii_case(file_type.media_type())) {
        return Err(invalid(&format!(
            "The Content-Type of this upload is {}.",
            file_type.media_type()
        ))
        .into());
    }
    let announced = row.announced();
    let length = request
        .header("content-length")
        .and_then(|value| value.trim().parse::<u64>().ok());
    if length != Some(announced) {
        return Err(invalid(&format!(
            "The Content-Length of this upload is {announced}."
        ))
        .into());
    }
    let body = request.content().cloned().unwrap_or_default();
    if body.len() as u64 != announced {
        return Err(invalid(&format!("The body of this upload has {announced} bytes.")).into());
    }

    validate_file(&settings, file_type, body.clone(), announced).await?;
    AssetStore::current().await.put(&row.key(), body).await?;
    Ok(())
}

/// The status of a fault registered for the target `asset.put`, after its delay; `None` without a
/// fault, or with a fault that only delays.
#[allow(clippy::unused_async, reason = "test mode waits out a fault's delay")]
async fn fault() -> Option<u16> {
    #[cfg(feature = "testing")]
    if let Some(fault) = crate::testing::faults::take("asset.put") {
        if let Some(delay) = fault.delay_ms {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        return fault.status;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_limit_grows_with_the_upload_limit() {
        assert_eq!(time_limit(52_428_800), Duration::from_secs(60 + 512));
        assert_eq!(time_limit(1), Duration::from_secs(61));
        assert_eq!(time_limit(102_401), Duration::from_secs(62));
    }
}
