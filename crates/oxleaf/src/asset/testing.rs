//! The fault and recording layer of the asset disk, with the cargo feature `testing`.
//!
//! Every operation of [`AssetStore`](super::AssetStore) passes through the app's [`Faults`]: it is
//! recorded with its key, it fails with `Unavailable` without reaching the disk when a test told the
//! layer to fail the next operation of its kind, a put waits while a test holds puts, and an
//! operation on a key waits while a test holds the next operation of its kind on that key. Test mode
//! registers one `Faults` per app; the test kit hands it out with `TestApp::asset_faults()`.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::watch;

use super::store::Op;
use crate::action::{Error, ErrorData, ErrorKind};

/// An operation of the asset disk.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DiskOp {
    /// [`AssetStore::url`](super::AssetStore::url): the public URL of an object.
    Url,
    /// [`AssetStore::put`](super::AssetStore::put): writing an object.
    Put,
    /// [`AssetStore::get`](super::AssetStore::get): reading an object.
    Get,
    /// [`AssetStore::size`](super::AssetStore::size): the size of an object.
    Size,
    /// [`AssetStore::delete`](super::AssetStore::delete): deleting an object.
    Delete,
    /// [`AssetStore::rename`](super::AssetStore::rename): moving an object to another key.
    Rename,
}

impl From<Op> for DiskOp {
    fn from(op: Op) -> DiskOp {
        match op {
            Op::Url => DiskOp::Url,
            Op::Put => DiskOp::Put,
            Op::Get => DiskOp::Get,
            Op::Size => DiskOp::Size,
            Op::Delete => DiskOp::Delete,
            Op::Rename => DiskOp::Rename,
        }
    }
}

/// The asset disk's fault and recording layer of one app: a shared handle.
#[derive(Clone, Debug, Default)]
pub struct Faults {
    inner: Arc<Mutex<State>>,
}

#[derive(Debug, Default)]
struct State {
    operations: Vec<(DiskOp, String)>,
    fail_next: Vec<DiskOp>,
    fail_next_on: Vec<(DiskOp, String)>,
    hold: Option<watch::Receiver<bool>>,
    hold_next_on: Vec<(DiskOp, String, watch::Receiver<bool>)>,
}

impl Faults {
    /// Every operation since the last [`clear`](Self::clear), with its key, oldest first. A rename
    /// is recorded with the key it moves from.
    #[must_use]
    pub fn operations(&self) -> Vec<(DiskOp, String)> {
        self.lock().operations.clone()
    }

    /// Forgets the recorded operations.
    pub fn clear(&self) {
        self.lock().operations.clear();
    }

    /// The next operation of that kind fails with `Unavailable` without reaching the disk.
    pub fn fail_next(&self, op: DiskOp) {
        self.lock().fail_next.push(op);
    }

    /// The next operation of that kind on `key` fails with `Unavailable` without reaching the disk;
    /// a rename is matched by the key it moves from.
    pub fn fail_next_on(&self, op: DiskOp, key: &str) {
        self.lock().fail_next_on.push((op, key.to_owned()));
    }

    /// Puts wait until the returned hold is released or dropped.
    #[must_use]
    pub fn hold_puts(&self) -> PutHold {
        let (sender, receiver) = watch::channel(false);
        self.lock().hold = Some(receiver);
        Hold { sender }
    }

    /// The next operation of that kind on `key` waits until the returned hold is released or
    /// dropped; it is recorded before it waits. A rename is matched by the key it moves from.
    #[must_use]
    pub fn hold_next_on(&self, op: DiskOp, key: &str) -> Hold {
        let (sender, receiver) = watch::channel(false);
        self.lock()
            .hold_next_on
            .push((op, key.to_owned(), receiver));
        Hold { sender }
    }

    /// Records an operation and applies what the test asked for.
    pub(crate) async fn pass(&self, op: DiskOp, key: &str) -> Result<(), Error> {
        let (fails, hold) = {
            let mut state = self.lock();
            state.operations.push((op, key.to_owned()));
            let fails = state
                .fail_next
                .iter()
                .position(|pending| *pending == op)
                .map(|at| state.fail_next.remove(at))
                .is_some()
                || state
                    .fail_next_on
                    .iter()
                    .position(|(pending, on)| *pending == op && on == key)
                    .map(|at| state.fail_next_on.remove(at))
                    .is_some();
            let held = state
                .hold_next_on
                .iter()
                .position(|(pending, on, _)| *pending == op && on == key)
                .map(|at| state.hold_next_on.remove(at).2);
            let hold = match op {
                DiskOp::Put => held.or_else(|| state.hold.clone()),
                _ => held,
            };
            (fails, hold)
        };
        if fails {
            return Err(Error::new(
                ErrorKind::Unavailable,
                "The asset disk is unavailable.",
                ErrorData::None,
            ));
        }
        if let Some(mut hold) = hold {
            // A hold that was dropped without a release ends the wait too.
            let _ = hold.wait_for(|released| *released).await;
        }
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A hold on operations of the asset disk: the puts of [`Faults::hold_puts`], or the one operation
/// of [`Faults::hold_next_on`]. They wait until it is released or dropped.
#[derive(Debug)]
pub struct Hold {
    sender: watch::Sender<bool>,
}

/// The hold of [`Faults::hold_puts`].
pub type PutHold = Hold;

impl Hold {
    /// Lets the waiting operations and every later one it holds go.
    pub fn release(self) {
        drop(self);
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let _ = self.sender.send(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[laravel::test]
    async fn a_failure_is_for_the_next_operation_of_its_kind_only() {
        let faults = Faults::default();
        faults.fail_next(DiskOp::Put);

        assert!(faults.pass(DiskOp::Get, "a").await.is_ok());
        let failed = faults.pass(DiskOp::Put, "b").await.expect_err("fails");
        assert_eq!(failed.kind, ErrorKind::Unavailable);
        assert!(faults.pass(DiskOp::Put, "c").await.is_ok());
        assert_eq!(
            faults.operations(),
            [
                (DiskOp::Get, "a".to_owned()),
                (DiskOp::Put, "b".to_owned()),
                (DiskOp::Put, "c".to_owned())
            ]
        );
        faults.clear();
        assert!(faults.operations().is_empty());
    }

    #[laravel::test]
    async fn a_failure_on_a_key_is_for_the_next_operation_of_its_kind_on_that_key_only() {
        let faults = Faults::default();
        faults.fail_next_on(DiskOp::Rename, "b");

        assert!(faults.pass(DiskOp::Rename, "a").await.is_ok());
        assert!(faults.pass(DiskOp::Delete, "b").await.is_ok());
        let failed = faults.pass(DiskOp::Rename, "b").await.expect_err("fails");
        assert_eq!(failed.kind, ErrorKind::Unavailable);
        assert!(faults.pass(DiskOp::Rename, "b").await.is_ok());
    }

    #[laravel::test]
    async fn a_put_waits_until_the_hold_is_released() {
        let faults = Faults::default();
        let hold = faults.hold_puts();
        let waiting = {
            let faults = faults.clone();
            tokio::spawn(async move { faults.pass(DiskOp::Put, "k").await })
        };
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());

        hold.release();

        assert!(waiting.await.expect("joins").is_ok());
    }

    #[laravel::test]
    async fn a_hold_on_a_key_holds_the_next_operation_of_its_kind_on_that_key_only() {
        let faults = Faults::default();
        let hold = faults.hold_next_on(DiskOp::Rename, "b");

        assert!(faults.pass(DiskOp::Rename, "a").await.is_ok());
        assert!(faults.pass(DiskOp::Delete, "b").await.is_ok());
        let waiting = {
            let faults = faults.clone();
            tokio::spawn(async move { faults.pass(DiskOp::Rename, "b").await })
        };
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());
        assert_eq!(
            faults.operations().last(),
            Some(&(DiskOp::Rename, "b".to_owned()))
        );
        assert!(faults.pass(DiskOp::Rename, "b").await.is_ok());

        hold.release();

        assert!(waiting.await.expect("joins").is_ok());
    }
}
