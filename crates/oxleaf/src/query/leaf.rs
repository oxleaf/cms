use laravel::time::Timestamp;

use super::source::reads;
use super::{LeafQuery, SiteKey, Source};
use crate::editorial::Status;
use crate::id::LeafId;
use crate::schema::ContentType;
use crate::storage::{Fields, LeafSummary, ParentRef, StorageError, StoredLeaf, Variant, Version};

/// A leaf on a site as a read returns it, with its fields as `T`: a content type struct, or the
/// raw field object ([`Fields`]) for a read over any content type.
///
/// ```ignore
/// let news = Leaf::<Article>::query()
///     .site("demo-en")
///     .where_rel("category", category)
///     .order_by("-published_at")
///     .limit(20)
///     .get(&storage)
///     .await?;
/// ```
#[derive(Clone, Debug)]
pub struct Leaf<T> {
    /// The leaf's id, the same on every site.
    pub id: LeafId,
    /// The handle of the site the leaf was read on.
    pub site: String,
    /// The handle of the leaf's content type.
    pub content_type: String,
    /// The leaf's parent: one of the two roots or a parent leaf.
    pub parent: ParentRef,
    /// The effective slug.
    pub slug: String,
    /// The effective path within the site, without the site's prefix.
    pub path: String,
    /// The title of the variant that was read.
    pub title: String,
    /// Which document was read: the working draft or the live version.
    pub variant: Variant,
    /// The stored status of the leaf on the site.
    pub status: Status,
    /// The version of the working draft at the time of the read.
    pub version: Version,
    /// When the current live version went live; `None` without a live version.
    pub published_at: Option<Timestamp>,
    /// When the document that was read was written.
    pub written_at: Timestamp,
    /// The fields of the document that was read, as a content type struct or the raw field
    /// object.
    pub fields: T,
}

impl<T: ContentType> Leaf<T> {
    /// A query over the leaves of `T`'s content type. Published reads unless switched with
    /// [`LeafQuery::working_draft`].
    #[must_use]
    pub fn query() -> LeafQuery<T> {
        LeafQuery::new(Some(T::HANDLE), typed::<T>)
    }

    /// One published leaf by id, or `None`, also when the leaf has another content type.
    ///
    /// # Errors
    ///
    /// A `StorageError` when the database fails.
    pub async fn find(
        src: impl Source,
        site: &(impl SiteKey + ?Sized),
        id: LeafId,
    ) -> Result<Option<Leaf<T>>, StorageError> {
        let stored = reads(&src)
            .await?
            .load(id, site.site_handle(), Variant::Live)
            .await?;
        Ok(of_type(stored))
    }

    /// One published leaf by its path on the site, or `None`, also when the leaf at that path has
    /// another content type.
    ///
    /// # Errors
    ///
    /// A `StorageError` when the database fails.
    pub async fn by_path(
        src: impl Source,
        site: &(impl SiteKey + ?Sized),
        path: &str,
    ) -> Result<Option<Leaf<T>>, StorageError> {
        let stored = reads(&src)
            .await?
            .resolve_path(site.site_handle(), path, Variant::Live)
            .await?;
        Ok(of_type(stored))
    }
}

impl<T> Leaf<T> {
    /// The leaf of a stored document, its fields converted with `convert`.
    pub(crate) fn from_stored(stored: StoredLeaf, convert: fn(Fields) -> T) -> Leaf<T> {
        let StoredLeaf {
            summary,
            variant,
            document,
            written_at,
            ..
        } = stored;
        let title = match variant {
            Variant::Draft => summary.title,
            Variant::Live => summary.live_title.unwrap_or(summary.title),
        };
        Leaf {
            id: summary.id,
            site: summary.site,
            content_type: summary.content_type,
            parent: summary.parent,
            slug: summary.slug.unwrap_or_default(),
            path: summary.path.unwrap_or_default(),
            title,
            variant,
            status: summary.status,
            // A row with a document always has its localization, and with it a version.
            version: summary.version.unwrap_or(Version::FIRST),
            published_at: summary.published_at,
            written_at,
            fields: convert(document.fields),
        }
    }
}

/// A query over leaves of any content type; `fields` is the raw field object. A filter or an order
/// that names a field needs [`content_types`](LeafQuery::content_types) first; without it only the
/// system order keys and the references anywhere (`references_leaf`, `references_asset`) resolve.
#[must_use]
pub fn leaves() -> LeafQuery<Fields> {
    LeafQuery::new(None, raw)
}

/// The leaf at a path on a site, of any content type: the lookup routing uses. `path` is the path
/// within the site, without the site's prefix, compared exactly.
///
/// # Errors
///
/// A `StorageError` when the database fails.
pub async fn by_path(
    src: impl Source,
    site: &(impl SiteKey + ?Sized),
    path: &str,
    variant: Variant,
) -> Result<Option<Leaf<Fields>>, StorageError> {
    let stored = reads(&src)
        .await?
        .resolve_path(site.site_handle(), path, variant)
        .await?;
    Ok(stored.map(|stored| Leaf::from_stored(stored, raw)))
}

/// The ancestors of a leaf on a site, from the top down, without the leaf itself. The `/_data`
/// system node is never one of them: a direct child of `/_data` has no ancestors.
///
/// # Errors
///
/// A `StorageError` when the database fails.
pub async fn ancestors(
    src: impl Source,
    site: &(impl SiteKey + ?Sized),
    leaf: LeafId,
) -> Result<Vec<LeafSummary>, StorageError> {
    reads(&src).await?.ancestors(leaf, site.site_handle()).await
}

fn typed<T: ContentType>(fields: Fields) -> T {
    T::from_fields(&fields)
}

fn raw(fields: Fields) -> Fields {
    fields
}

fn of_type<T: ContentType>(stored: Option<StoredLeaf>) -> Option<Leaf<T>> {
    stored
        .filter(|stored| stored.summary.content_type == T::HANDLE)
        .map(|stored| Leaf::from_stored(stored, typed::<T>))
}
