use std::sync::Arc;

use crate::storage::{Storage, StorageRead, Tx};

/// What a read runs on: the storage handle, or the transaction of an action, whose reads see its
/// own writes.
///
/// ```ignore
/// let committed = Leaf::<Article>::query().site("demo-en").count(&storage).await?;
/// let with_my_writes = Leaf::<Article>::query().site("demo-en").count(&mut tx).await?;
/// ```
///
/// The trait is sealed: it is implemented for `&dyn Storage`, `&Arc<dyn Storage>` and `&mut Tx`
/// only.
pub trait Source: sealed::Reads {}

impl Source for &dyn Storage {}
impl Source for &Arc<dyn Storage> {}
impl Source for &mut Tx {}

mod sealed {
    use crate::storage::StorageRead;

    pub trait Reads {
        fn reads(&self) -> &dyn StorageRead;
    }
}

impl sealed::Reads for &dyn Storage {
    fn reads(&self) -> &dyn StorageRead {
        *self
    }
}

impl sealed::Reads for &Arc<dyn Storage> {
    fn reads(&self) -> &dyn StorageRead {
        &***self
    }
}

impl sealed::Reads for &mut Tx {
    fn reads(&self) -> &dyn StorageRead {
        &**self
    }
}

/// The storage reads of a source.
pub(super) fn reads(src: &impl Source) -> &dyn StorageRead {
    sealed::Reads::reads(src)
}

/// Anything that names a site: a handle (`&str`, `String`), a `Site` of the registry, or the
/// `SiteContext` of a request.
pub trait SiteKey {
    /// The site's handle.
    fn site_handle(&self) -> &str;
}

impl SiteKey for str {
    fn site_handle(&self) -> &str {
        self
    }
}

impl SiteKey for String {
    fn site_handle(&self) -> &str {
        self
    }
}
