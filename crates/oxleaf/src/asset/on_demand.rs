//! The transform endpoint: `GET /__oxleaf/assets/i/{signature}/{asset_id}/{spec}.{ext}`.
//!
//! It serves the signed URLs of [`adhoc_url`](super::adhoc_url) and the on-demand URLs of planned
//! derivatives of named transforms (`t-{transform}-{width}`, the built-in thumbnail included). The
//! first request generates the derivative, stores it on the asset disk and redirects to it; later
//! requests only redirect. The route has no middleware group (no session, no cookie) and answers on
//! every host.
//!
//! The handler answers, in this order: 404 for a path that is not a canonical transform URL; 403
//! for a signature that neither `APP_KEY` nor a key of `APP_PREVIOUS_KEYS` gives (nothing is read);
//! 404 for an asset that does not exist, is in the trash or is not transformable, and for a named
//! derivative that is not in the asset's plan (also when the asset went to the trash or was purged
//! while its derivative was generated); 302 when the derivative is `ready`; 409
//! `adhoc_limit` when an ad-hoc size would be the asset's 65th; 503 with `Retry-After: 1` while two
//! generations already run in this process; otherwise it generates the derivative and answers 302.
//! The redirect goes to the derivative's URL on the asset disk with `Cache-Control: public,
//! max-age=300`. An encoder error marks the derivative `failed` and answers 500; a later request
//! tries again. Every error body is the error's JSON form.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use laravel::http::{IntoResponse as _, Redirect, Request, Response};

use super::adhoc::{self, SIGNATURE_LEN, Spec};
use super::config::AssetSettings;
use super::derivatives::{self, Placed, RowState, RowWrite, derivative_key};
use super::engine::TransformEngine;
use super::generate::{settings, storage, write};
use super::plan::{self, Encoding, ImageFacts, Planned};
use super::rows::{self, AssetRow};
use super::store::Fetched;
use super::transform::{Fit, OutputFormat, THUMBNAIL, Transform};
use super::{AssetStore, original_key};
use crate::action::{Error, ErrorData, ErrorKind, Runtime};
use crate::id::AssetId;

/// The path of the endpoint: everything after the prefix, read by the handler, so a path that is
/// not a transform URL gets the endpoint's own 404.
pub(crate) const PATH: &str = "/__oxleaf/assets/i/{*path}";

/// The most ad-hoc derivatives one asset has.
const ADHOC_LIMIT: u64 = 64;

/// The most generations that run at the same time in one process.
const GENERATIONS: usize = 2;

/// The generations of the transform endpoint that run now, one counter per app.
#[derive(Clone, Debug, Default)]
pub(crate) struct Generations {
    running: Arc<AtomicUsize>,
}

impl Generations {
    /// Starts a generation, or `None` while [`GENERATIONS`] already run.
    fn start(&self) -> Option<Running> {
        let mut current = self.running.load(Ordering::SeqCst);
        loop {
            if current >= GENERATIONS {
                return None;
            }
            match self.running.compare_exchange(
                current,
                current + 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => {
                    return Some(Running {
                        running: Arc::clone(&self.running),
                    });
                }
                Err(now) => current = now,
            }
        }
    }
}

/// A running generation; it ends when dropped.
struct Running {
    running: Arc<AtomicUsize>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.running.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What the handler answers instead of a redirect.
enum Refusal {
    /// The error, as its JSON form with its kind's status.
    Error(Error),
    /// Two generations already run: 503 with `Retry-After: 1`.
    Busy,
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Refusal {
        Refusal::Error(error)
    }
}

/// The handler of `GET /__oxleaf/assets/i/{signature}/{asset_id}/{spec}.{ext}`.
///
/// # Errors
///
/// None of its own: every answer, an error included, is a response.
pub(crate) async fn transform(request: Request) -> laravel::Result<Response> {
    let path = request.route("path").unwrap_or_default().to_owned();
    Ok(match handle(&path).await {
        Ok(url) => Redirect::to(url)
            .with_header("cache-control", "public, max-age=300")
            .into_response(),
        Err(Refusal::Error(error)) => crate::install::error_response(&error.concealed()),
        Err(Refusal::Busy) => crate::install::error_response(&Error::new(
            ErrorKind::Unavailable,
            "Too many images are being generated. Try again in a second.",
            ErrorData::None,
        ))
        .with_header("retry-after", "1"),
    })
}

/// A transform URL taken apart.
struct Target<'a> {
    signature: &'a str,
    asset: AssetId,
    /// `{asset_id}/{spec}.{ext}`, what the signature covers.
    signed: &'a str,
    spec: Spec,
    ext: &'a str,
}

/// Reads `{signature}/{asset_id}/{spec}.{ext}`; `None` when it is not a canonical transform URL.
fn target(path: &str) -> Option<Target<'_>> {
    let (signature, signed) = path.split_once('/')?;
    let (asset_text, file) = signed.split_once('/')?;
    let (spec, ext) = file.rsplit_once('.')?;
    let signature_valid = signature.len() == SIGNATURE_LEN
        && signature
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    let asset: AssetId = asset_text.parse().ok()?;
    if !signature_valid || asset.to_string() != asset_text {
        return None;
    }
    Some(Target {
        signature,
        asset,
        signed,
        spec: Spec::parse(spec, encoding_of(ext)?)?,
        ext,
    })
}

/// The encoding an extension names, as far as the URL alone tells: `jpg`, `png` or `webp`.
fn encoding_of(ext: &str) -> Option<Encoding> {
    match ext {
        "jpg" => Some(Encoding::Jpeg),
        "png" => Some(Encoding::Png),
        "webp" => Some(Encoding::WebpLossless),
        _ => None,
    }
}

/// The output format an extension asks for.
fn format_of(ext: &str) -> OutputFormat {
    match ext {
        "png" => OutputFormat::Png,
        "webp" => OutputFormat::Webp,
        _ => OutputFormat::Jpeg,
    }
}

fn not_found(path: &str) -> Error {
    Error::not_found("transform", path)
}

async fn handle(path: &str) -> Result<String, Refusal> {
    let Some(target) = target(path) else {
        return Err(not_found(path).into());
    };
    if !adhoc::verify(target.signature, target.signed) {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "The transform URL is not signed by this app.",
            ErrorData::PermissionDenied {
                permission: None,
                site: None,
                reason: None,
            },
        )
        .into());
    }
    let id = target.asset;
    let storage = storage().await?;
    let settings = settings().await?;
    let runtime = laravel::resolve::<Runtime>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?;
    let exec = runtime.reader.exec();
    let Some(row) = rows::by_id(&exec, id)
        .await?
        .filter(|row| row.trashed_at.is_none())
    else {
        return Err(not_found(path).into());
    };
    let stored = derivatives::rows_of(&exec, &[id]).await?;
    let Some(facts) = derivatives::image_facts(&row) else {
        return Err(not_found(path).into());
    };
    let Some(planned) = planned(&target, &facts, &settings) else {
        return Err(not_found(path).into());
    };

    let store = AssetStore::current().await;
    let current = stored
        .iter()
        .find(|derivative| derivative.spec_hash == planned.spec_hash);
    if let Some(ready) = current.filter(|derivative| derivative.state == "ready") {
        return Ok(store.url(&derivative_key(id, &ready.storage_key)).await?);
    }
    if planned.adhoc {
        let others = stored
            .iter()
            .filter(|derivative| {
                derivative.transform.is_none() && derivative.spec_hash != planned.spec_hash
            })
            .count() as u64;
        if others >= ADHOC_LIMIT {
            return Err(Error::conflict(
                "adhoc_limit",
                serde_json::json!({ "limit": ADHOC_LIMIT }),
                format!("This asset already has {ADHOC_LIMIT} ad-hoc sizes."),
            )
            .into());
        }
    }
    let generations = laravel::resolve::<Generations>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?;
    let Some(_running) = generations.start() else {
        return Err(Refusal::Busy);
    };
    generate(&*storage, &store, &row, &settings, planned, path).await
}

/// The derivative a target names on an image: an ad-hoc size with the single density 1, or the
/// planned derivative of a named transform with that width and format; `None` when the plan has no
/// such derivative.
fn planned(target: &Target<'_>, facts: &ImageFacts, settings: &AssetSettings) -> Option<Planned> {
    match &target.spec {
        Spec::Size {
            width,
            height,
            contain,
            quality,
        } => {
            let fit = (width.is_some() && height.is_some()).then_some(if *contain {
                Fit::Contain
            } else {
                Fit::Cover
            });
            plan::plan_adhoc(*width, *height, fit, format_of(target.ext), *quality, facts)
        }
        Spec::Named { transform, width } => {
            let transform: Transform = if transform == THUMBNAIL {
                Transform::thumbnail()
            } else {
                settings
                    .transforms
                    .iter()
                    .find(|registered| registered.handle() == transform)?
                    .clone()
            };
            plan::plan_transform(&transform, facts)
                .1
                .into_iter()
                .find(|planned| {
                    planned.width == *width && planned.encoding.extension() == target.ext
                })
        }
    }
}

/// Generates one derivative from the original, stores it and writes its row: `ready` with a
/// redirect to it, or `failed` with a 500 when the encoder fails. An asset that went to the trash
/// (or was purged) meanwhile gets the row, its object moved under the trash prefix, and a 404
/// ([`derivatives::write_stored`]).
async fn generate(
    storage: &dyn crate::storage::Storage,
    store: &AssetStore,
    row: &AssetRow,
    settings: &AssetSettings,
    planned: Planned,
    path: &str,
) -> Result<String, Refusal> {
    let id = row.id;
    let key = original_key(id, &row.storage_name);
    let original = match store.fetch(&key, settings.max_upload_bytes).await? {
        Fetched::Found(bytes) => bytes,
        Fetched::Missing => {
            return Err(Error::new(
                ErrorKind::Unavailable,
                format!("The original {key} is missing."),
                ErrorData::None,
            )
            .into());
        }
        Fetched::TooLarge => {
            return Err(Error::new(
                ErrorKind::Internal,
                format!(
                    "The original {key} is larger than {} bytes.",
                    settings.max_upload_bytes
                ),
                ErrorData::None,
            )
            .into());
        }
    };
    let rendered = TransformEngine::generate(
        original,
        row.file_type.clone(),
        settings.max_image_pixels,
        vec![planned.clone()],
    )
    .await?;
    let (mut states, disk_error) = derivatives::store_rendered(store, id, rendered).await;
    if let Some(error) = disk_error {
        return Err(error.into());
    }
    let Some(done) = states.pop() else {
        return Err(Error::new(
            ErrorKind::Internal,
            "The derivative was not rendered.",
            ErrorData::None,
        )
        .into());
    };
    let now = crate::clock::now();
    let placed = write(storage, async |exec| {
        derivatives::write_stored(exec, id, std::slice::from_ref(&done), RowWrite::Upsert, now)
            .await
    })
    .await?;
    if placed == Placed::Trash {
        super::trash::settle_or_leave(storage, id).await;
    }
    if placed != Placed::Library {
        return Err(not_found(path).into());
    }
    let (planned, state) = done;
    match state {
        RowState::Ready(_) => Ok(store.url(&derivative_key(id, &planned.storage_key)).await?),
        RowState::Failed(error) => Err(Error::new(
            ErrorKind::Internal,
            format!(
                "The derivative {} did not encode: {error}",
                planned.storage_key
            ),
            ErrorData::None,
        )
        .into()),
        RowState::Pending => Err(Error::new(
            ErrorKind::Unavailable,
            "The asset disk is unavailable.",
            ErrorData::None,
        )
        .into()),
    }
}
