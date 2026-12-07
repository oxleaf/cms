use laravel::pagination::Paginator;
use serde::{Deserialize, Serialize};

/// One page of a paged list read: `{ items, total, page, per_page }`. A page past the end has no
/// items.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Page<R> {
    pub items: Vec<R>,
    /// Every matching row, on every page.
    pub total: u64,
    pub page: u32,
    pub per_page: u32,
}

/// The framework's paginator for the page, for site rendering: a view or a page component gets its
/// page links. The links start from the current request's URL, or from the app's URL outside a
/// request, so the conversion runs in the app's context.
///
/// ```ignore
/// let page = Leaf::<Article>::query().site(&site).paginate(&storage, current, 20).await?;
/// let paginator: Paginator<Leaf<Article>> = page.into();
/// ```
impl<R> From<Page<R>> for Paginator<R> {
    fn from(page: Page<R>) -> Paginator<R> {
        Paginator::new(
            page.items,
            page.total,
            u64::from(page.per_page),
            u64::from(page.page),
        )
    }
}
