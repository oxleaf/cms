//! `AssetStore`: the thin wrapper over the framework's disk `oxleaf-assets`.

use laravel::storage::{Bytes, Disk, NotFound, TooLarge};

use crate::action::{Error, ErrorData, ErrorKind};

/// The asset disk: every object of every asset, read and written through the framework's
/// `laravel::storage::Disk` named `oxleaf-assets`. It adds what the library needs on top: answers for
/// a missing object, an idempotent move, and every disk error as `Unavailable`. With the cargo
/// feature `testing` every operation passes through the app's
/// [`Faults`](super::testing::Faults).
///
/// The disk is looked up by name when an operation runs, never at boot, so a test can install the
/// framework's storage fake before anything resolves it.
#[derive(Clone, Debug)]
pub struct AssetStore {
    #[cfg(feature = "testing")]
    faults: Option<super::testing::Faults>,
}

impl AssetStore {
    /// The name of the disk.
    pub const DISK: &'static str = "oxleaf-assets";

    /// The store of the current app.
    ///
    /// # Panics
    ///
    /// Panics outside an app (a request, a console command, a job or `Application::scope`).
    #[allow(
        clippy::unused_async,
        reason = "with the feature testing it resolves the app's fault layer"
    )]
    pub async fn current() -> AssetStore {
        AssetStore {
            #[cfg(feature = "testing")]
            faults: laravel::resolve::<super::testing::Faults>()
                .await
                .ok()
                .map(|faults| (*faults).clone()),
        }
    }

    /// The public URL of an object: a bucket's public URL, or for a public local disk the origin of
    /// the request being handled (`APP_URL` outside a request) followed by the disk's mount.
    ///
    /// # Errors
    ///
    /// `Unavailable` when the disk is not configured or has no public URL.
    pub async fn url(&self, key: &str) -> Result<String, Error> {
        self.before(Op::Url, key).await?;
        let key = key.to_owned();
        on_disk(move |disk| async move { disk.url(&key).await })?
            .await
            .map_err(unavailable)
    }

    /// Writes an object, replacing one with the same key. The disk takes its content type from the
    /// key's extension.
    ///
    /// # Errors
    ///
    /// `Unavailable` when the disk fails.
    pub async fn put(&self, key: &str, bytes: Bytes) -> Result<(), Error> {
        self.before(Op::Put, key).await?;
        let key = key.to_owned();
        on_disk(move |disk| async move { disk.put(&key, bytes).await })?
            .await
            .map_err(unavailable)
    }

    /// Reads an object of at most `limit` bytes; `None` when there is no such object.
    ///
    /// # Errors
    ///
    /// `Unavailable` when the disk fails or the object is larger than `limit`.
    pub async fn get(&self, key: &str, limit: u64) -> Result<Option<Bytes>, Error> {
        match self.fetch(key, limit).await? {
            Fetched::Found(bytes) => Ok(Some(bytes)),
            Fetched::Missing => Ok(None),
            Fetched::TooLarge => Err(Error::new(
                ErrorKind::Unavailable,
                format!("The object {key} is larger than {limit} bytes."),
                ErrorData::None,
            )),
        }
    }

    /// Reads an object of at most `limit` bytes, and says whether it is missing or larger.
    ///
    /// # Errors
    ///
    /// `Unavailable` when the disk fails.
    pub(crate) async fn fetch(&self, key: &str, limit: u64) -> Result<Fetched, Error> {
        self.before(Op::Get, key).await?;
        let owned = key.to_owned();
        match on_disk(move |disk| async move { disk.get_with_limit(&owned, limit).await })?.await {
            Ok(bytes) => Ok(Fetched::Found(bytes)),
            Err(error) if error.is::<NotFound>() => Ok(Fetched::Missing),
            Err(error) if error.is::<TooLarge>() => Ok(Fetched::TooLarge),
            Err(error) => Err(unavailable(error)),
        }
    }

    /// The size of an object in bytes; `None` when there is no such object.
    ///
    /// # Errors
    ///
    /// `Unavailable` when the disk fails.
    pub async fn size(&self, key: &str) -> Result<Option<u64>, Error> {
        self.before(Op::Size, key).await?;
        let owned = key.to_owned();
        match on_disk(move |disk| async move { disk.size(&owned).await })?.await {
            Ok(size) => Ok(Some(size)),
            Err(error) if error.is::<NotFound>() => Ok(None),
            Err(error) => Err(unavailable(error)),
        }
    }

    /// Deletes an object; succeeds when there is no such object.
    ///
    /// # Errors
    ///
    /// `Unavailable` when the disk fails.
    pub async fn delete(&self, key: &str) -> Result<(), Error> {
        self.before(Op::Delete, key).await?;
        let key = key.to_owned();
        on_disk(move |disk| async move { disk.delete(&key).await })?
            .await
            .map_err(unavailable)
    }

    /// Moves one object; succeeds when `from` is absent and `to` exists, so an interrupted move of
    /// many objects can be repeated.
    ///
    /// # Errors
    ///
    /// `Unavailable` when the disk fails, and when neither `from` nor `to` exists.
    pub async fn rename(&self, from: &str, to: &str) -> Result<(), Error> {
        self.transfer(from, to, true).await.map(|_| ())
    }

    /// Copies the object for a move whose source must survive until the asset row is locked
    /// again. Returns false if an earlier attempt already moved the object.
    pub(crate) async fn copy_for_move(&self, from: &str, to: &str) -> Result<bool, Error> {
        self.transfer(from, to, false).await
    }

    async fn transfer(&self, from: &str, to: &str, remove_source: bool) -> Result<bool, Error> {
        self.before(Op::Rename, from).await?;
        let (source, target) = (from.to_owned(), to.to_owned());
        let moved = on_disk(move |disk| async move {
            let result = if remove_source {
                disk.move_to(&source, &target).await
            } else {
                disk.copy(&source, &target).await
            };
            match result {
                Err(error) if error.is::<NotFound>() => match disk.exists(&target).await {
                    Ok(true) => Ok(false),
                    Ok(false) => Err(error),
                    Err(other) => Err(other),
                },
                outcome => outcome.map(|()| true),
            }
        })?;
        moved.await.map_err(unavailable)
    }

    /// What the fault layer does before an operation: records it, fails it when told to, and holds
    /// a put while a hold is open.
    #[allow(
        clippy::unused_async,
        reason = "the fault layer of the feature testing awaits a hold"
    )]
    async fn before(&self, op: Op, key: &str) -> Result<(), Error> {
        #[cfg(feature = "testing")]
        if let Some(faults) = &self.faults {
            return faults.pass(op.into(), key).await;
        }
        let _ = (op, key);
        Ok(())
    }
}

/// What [`AssetStore::fetch`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fetched {
    Found(Bytes),
    Missing,
    /// The object is larger than the limit.
    TooLarge,
}

/// The operations of the store.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    Url,
    Put,
    Get,
    Size,
    Delete,
    Rename,
}

/// Runs an operation on the disk `oxleaf-assets` of the current app, as a boxed future that owns
/// the disk: the framework's disk holds the HTTP client of the bucket drivers, whose types make the
/// futures of every caller too deep for the compiler to prove `Send` otherwise.
fn on_disk<T, F>(
    run: impl FnOnce(Disk) -> F,
) -> Result<std::pin::Pin<Box<dyn std::future::Future<Output = laravel::Result<T>> + Send>>, Error>
where
    F: std::future::Future<Output = laravel::Result<T>> + Send + 'static,
{
    let disk = laravel::storage::disk(AssetStore::DISK).map_err(unavailable)?;
    Ok(Box::pin(run(disk)))
}

/// A disk error as the library reports it.
pub(crate) fn unavailable(error: laravel::Error) -> Error {
    tracing::warn!(target: "oxleaf", "oxleaf: the asset disk failed: {error:#}");
    Error::new(
        ErrorKind::Unavailable,
        "The asset disk is unavailable.",
        ErrorData::None,
    )
}
