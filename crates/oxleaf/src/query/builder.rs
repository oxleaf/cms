use super::source::reads;
use super::{
    Filter, Found, Leaf, Load, OrderBy, OrderKey, Page, QueryError, QuerySpec, ReadScope, SiteKey,
    Source, SystemKey, TreeSet,
};
use crate::editorial::Status;
use crate::id::{AssetId, LeafId};
use crate::schema::ContentType;
use crate::storage::{
    Fields, IndexValue, LeafSummary, PER_PAGE, ParentRef, StorageError, StorageRead, Variant,
};

/// A query over leaves: built with its methods, which take and return it by value and never fail,
/// and run by one of its terminals, which check it completely before any statement runs.
///
/// Start one with [`Leaf::query`] for a content type, or with [`leaves`](super::leaves) for any.
/// Every read is per site, so [`site`](Self::site) is required. Filters add up with AND; the
/// options that name a set (`ids`, `content_types`, `where_status`, `within`, `with_values`,
/// `matching`) replace an earlier call; the last of `child_of`, `children_of`, `children_of_any`, `descendants_of`
/// and `in_tree` wins.
pub struct LeafQuery<T> {
    spec: QuerySpec,
    convert: fn(Fields) -> T,
}

impl<T> Clone for LeafQuery<T> {
    fn clone(&self) -> Self {
        LeafQuery {
            spec: self.spec.clone(),
            convert: self.convert,
        }
    }
}

impl<T> std::fmt::Debug for LeafQuery<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LeafQuery")
            .field("spec", &self.spec)
            .finish_non_exhaustive()
    }
}

// Child predicates share the field operators, without the parent query's selectors or terminals.
macro_rules! field_filters {
    () => {
        /// The value of the index key equals `value`; on a multi-select any of its values.
        #[must_use]
        pub fn where_eq(self, key: impl Into<String>, value: impl Into<IndexValue>) -> Self {
            self.filter(Filter::Eq(key.into(), value.into()))
        }

        /// The value of the index key is one of `values`.
        #[must_use]
        pub fn where_in<V: Into<IndexValue>>(
            self,
            key: impl Into<String>,
            values: impl IntoIterator<Item = V>,
        ) -> Self {
            let values = values.into_iter().map(Into::into).collect();
            self.filter(Filter::In(key.into(), values))
        }

        /// The value of the index key is greater than `value`.
        #[must_use]
        pub fn where_gt(self, key: impl Into<String>, value: impl Into<IndexValue>) -> Self {
            self.filter(Filter::Gt(key.into(), value.into()))
        }

        /// The value of the index key is greater than or equal to `value`.
        #[must_use]
        pub fn where_gte(self, key: impl Into<String>, value: impl Into<IndexValue>) -> Self {
            self.filter(Filter::Gte(key.into(), value.into()))
        }

        /// The value of the index key is less than `value`.
        #[must_use]
        pub fn where_lt(self, key: impl Into<String>, value: impl Into<IndexValue>) -> Self {
            self.filter(Filter::Lt(key.into(), value.into()))
        }

        /// The value of the index key is less than or equal to `value`.
        #[must_use]
        pub fn where_lte(self, key: impl Into<String>, value: impl Into<IndexValue>) -> Self {
            self.filter(Filter::Lte(key.into(), value.into()))
        }

        /// `low <= value AND value <= high` for the value of the index key.
        #[must_use]
        pub fn where_between(
            self,
            key: impl Into<String>,
            low: impl Into<IndexValue>,
            high: impl Into<IndexValue>,
        ) -> Self {
            self.filter(Filter::Between(key.into(), low.into(), high.into()))
        }

        /// The document has no value for the index key.
        #[must_use]
        pub fn where_null(self, key: impl Into<String>) -> Self {
            self.filter(Filter::Null(key.into()))
        }

        /// The document has a value for the index key.
        #[must_use]
        pub fn where_not_null(self, key: impl Into<String>) -> Self {
            self.filter(Filter::NotNull(key.into()))
        }

        /// The document refers to the leaf in the relation, link or rich text field with that key.
        #[must_use]
        pub fn where_rel(self, key: impl Into<String>, leaf: LeafId) -> Self {
            self.filter(Filter::Rel {
                field: Some(key.into()),
                targets: vec![leaf],
            })
        }

        /// The document refers to any of the leaves in the field with that key.
        #[must_use]
        pub fn where_rel_any(self, key: impl Into<String>, leaves: &[LeafId]) -> Self {
            self.filter(Filter::Rel {
                field: Some(key.into()),
                targets: leaves.to_vec(),
            })
        }

        /// The document refers to the asset in the field with that key.
        #[must_use]
        pub fn where_asset(self, key: impl Into<String>, asset: AssetId) -> Self {
            self.filter(Filter::Asset {
                field: Some(key.into()),
                asset,
            })
        }

        /// The document refers to the leaf anywhere, blocks and list items included.
        #[must_use]
        pub fn references_leaf(self, leaf: LeafId) -> Self {
            self.filter(Filter::Rel {
                field: None,
                targets: vec![leaf],
            })
        }

        /// The document refers to the asset anywhere, blocks and list items included.
        #[must_use]
        pub fn references_asset(self, asset: AssetId) -> Self {
            self.filter(Filter::Asset { field: None, asset })
        }
    };
}

/// Field and reference predicates on a single child in [`LeafQuery::where_has_children`].
pub struct ChildFilters(Vec<Filter>);

impl ChildFilters {
    field_filters!();

    fn filter(mut self, filter: Filter) -> Self {
        self.0.push(filter);
        self
    }
}

impl<T> LeafQuery<T> {
    pub(crate) fn new(content_type: Option<&str>, convert: fn(Fields) -> T) -> LeafQuery<T> {
        LeafQuery {
            spec: QuerySpec {
                site: None,
                variant: Variant::Live,
                include_absent: false,
                content_types: content_type.map(|handle| vec![handle.to_owned()]),
                ids: None,
                tree: None,
                scope: ReadScope::all(),
                filters: Vec::new(),
                statuses: None,
                matching: None,
                order: Vec::new(),
                limit: None,
                offset: 0,
                load: Load::Summaries,
                child_count: false,
                values: Vec::new(),
            },
            convert,
        }
    }

    /// The site to read. Required: a query without one fails with `QueryError::SiteRequired`,
    /// and one with a handle the registry does not know with `StorageError::UnknownSite`.
    #[must_use]
    pub fn site(mut self, site: &(impl SiteKey + ?Sized)) -> Self {
        self.spec.site = Some(site.site_handle().to_owned());
        self
    }

    /// Published reads, the default: the leaves the site shows, with their live versions.
    #[must_use]
    pub fn published(mut self) -> Self {
        self.spec.variant = Variant::Live;
        self
    }

    /// Working-draft reads: every leaf with a localization on the site, with its working draft.
    #[must_use]
    pub fn working_draft(mut self) -> Self {
        self.spec.variant = Variant::Draft;
        self
    }

    /// Working-draft reads only: also the placeholders of the site, leaves of the group without a
    /// localization there. Only with [`summaries`](Self::summaries) and
    /// [`paginate_summaries`](Self::paginate_summaries).
    #[must_use]
    pub fn include_absent(mut self) -> Self {
        self.spec.include_absent = true;
        self
    }

    /// Only these leaves; unknown ids are ignored.
    #[must_use]
    pub fn ids(mut self, ids: &[LeafId]) -> Self {
        self.spec.ids = Some(ids.to_vec());
        self
    }

    /// The direct children of a root or of a leaf.
    #[must_use]
    pub fn child_of(self, parent: ParentRef) -> Self {
        self.in_tree(TreeSet::ChildrenOf(parent))
    }

    /// The direct children of a leaf.
    #[must_use]
    pub fn children_of(self, leaf: LeafId) -> Self {
        self.child_of(ParentRef::Leaf(leaf))
    }

    /// The direct children of any of these parents. Empty selects nothing. The 1,000-id
    /// limit applies before deduplication. This does not replace [`within`](Self::within).
    #[must_use]
    pub fn children_of_any(self, parents: &[LeafId]) -> Self {
        self.in_tree(TreeSet::ChildrenOfAny(parents.to_vec()))
    }

    /// Every leaf below a leaf, at any depth, without the leaf itself.
    #[must_use]
    pub fn descendants_of(self, leaf: LeafId) -> Self {
        self.in_tree(TreeSet::DescendantsOf(leaf))
    }

    /// The leaves of a tree set, such as `TreeSet::SiteTree` for the pages and their owned child
    /// leaves (a sitemap also checks that the content type is routable).
    #[must_use]
    pub fn in_tree(mut self, set: TreeSet) -> Self {
        self.spec.tree = Some(set);
        self
    }

    /// Only the leaves of a read scope.
    #[must_use]
    pub fn within(mut self, scope: ReadScope) -> Self {
        self.spec.scope = scope;
        self
    }

    field_filters!();

    /// Only parents with a visible direct child of type `C` matching every predicate.
    /// The child inherits this query's site, variant and read scope. An empty closure
    /// (`|q| q`) tests for any such child. Separate calls may match different children.
    ///
    /// ```ignore
    /// Leaf::<Product>::query().site("shop-en")
    ///     .where_has_children::<Variant>(|q| q.where_eq("available", true).where_lt("price", 50.0))
    ///     .paginate(&storage, 1, 12).await?;
    /// ```
    #[must_use]
    pub fn where_has_children<C: ContentType>(
        self,
        predicates: impl FnOnce(ChildFilters) -> ChildFilters,
    ) -> Self {
        self.filter(Filter::HasChildren {
            content_type: C::HANDLE.to_owned(),
            filters: predicates(ChildFilters(Vec::new())).0,
        })
    }

    /// Working-draft reads only: the stored status is one of these.
    #[must_use]
    pub fn where_status(mut self, statuses: &[Status]) -> Self {
        self.spec.statuses = Some(statuses.to_vec());
        self
    }

    /// Working-draft reads only: the leaf matches the search query `q`; a `q` without tokens
    /// restricts nothing.
    #[must_use]
    pub fn matching(mut self, q: impl Into<String>) -> Self {
        self.spec.matching = Some(q.into());
        self
    }

    /// Adds an order key: `"key"` ascending, `"-key"` descending. A sortable index key of the
    /// content type wins over a single relation field, which wins over a system key of the same
    /// name.
    #[must_use]
    pub fn order_by(mut self, key: &str) -> Self {
        let (key, descending) = match key.strip_prefix('-') {
            Some(key) => (key, true),
            None => (key, false),
        };
        self.spec.order.push(OrderKey {
            by: OrderBy::Key(key.to_owned()),
            descending,
        });
        self
    }

    /// Adds a system order key, whatever fields the content type has.
    #[must_use]
    pub fn order_by_system(mut self, key: SystemKey, descending: bool) -> Self {
        self.spec.order.push(OrderKey {
            by: OrderBy::System(key),
            descending,
        });
        self
    }

    /// At most `n` leaves.
    #[must_use]
    pub fn limit(mut self, n: u32) -> Self {
        self.spec.limit = Some(n);
        self
    }

    /// Skips the first `n` leaves.
    #[must_use]
    pub fn offset(mut self, n: u32) -> Self {
        self.spec.offset = n;
        self
    }

    /// Summaries only: fills `LeafSummary::child_count`.
    #[must_use]
    pub fn with_child_count(mut self) -> Self {
        self.spec.child_count = true;
        self
    }

    /// Summaries only: fills `LeafSummary::values` with the values of these index, relation and
    /// asset keys.
    #[must_use]
    pub fn with_values(mut self, keys: &[impl AsRef<str>]) -> Self {
        self.spec.values = keys.iter().map(|key| key.as_ref().to_owned()).collect();
        self
    }

    /// The leaves with their documents.
    ///
    /// # Errors
    ///
    /// `StorageError::Query` for a query its checks refuse, `UnknownSite` and `UnknownContentType`
    /// for handles the app does not know, and a `StorageError` when the database fails.
    pub async fn get(mut self, src: impl Source) -> Result<Vec<Leaf<T>>, StorageError> {
        self.spec.load = Load::Documents;
        let found = reads(&src).await?.find(&self.spec).await?;
        Ok(self.leaves(found))
    }

    /// The first leaf of the result, or `None`.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get).
    pub async fn first(mut self, src: impl Source) -> Result<Option<Leaf<T>>, StorageError> {
        self.spec.limit = Some(self.spec.limit.map_or(1, |limit| limit.min(1)));
        Ok(self.get(src).await?.into_iter().next())
    }

    /// The number of leaves; order, limit and offset are ignored.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get).
    pub async fn count(self, src: impl Source) -> Result<u64, StorageError> {
        reads(&src).await?.count(&self.spec).await
    }

    /// Whether the query finds a leaf.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get).
    pub async fn exists(mut self, src: impl Source) -> Result<bool, StorageError> {
        self.spec.limit = Some(self.spec.limit.map_or(1, |limit| limit.min(1)));
        self.spec.child_count = false;
        self.spec.values.clear();
        Ok(!self.summaries(src).await?.is_empty())
    }

    /// One page of the leaves with their documents, and their total. `page` starts at 1 and
    /// `per_page` is 1 to 200; a page beyond the last has no items. `limit` and `offset` are
    /// ignored.
    ///
    /// # Errors
    ///
    /// `QueryError::InvalidQuery` for a `page` or `per_page` out of range, and as
    /// [`get`](Self::get).
    pub async fn paginate(
        mut self,
        src: impl Source,
        page: u32,
        per_page: u32,
    ) -> Result<Page<Leaf<T>>, StorageError> {
        self.spec.load = Load::Documents;
        let (found, total) = paged(reads(&src).await?, &mut self.spec, page, per_page).await?;
        Ok(Page {
            items: self.leaves(found),
            total,
            page,
            per_page,
        })
    }

    /// The rows without documents: what lists, trees, pickers and reference resolution need.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get).
    pub async fn summaries(mut self, src: impl Source) -> Result<Vec<LeafSummary>, StorageError> {
        self.spec.load = Load::Summaries;
        Ok(reads(&src).await?.find(&self.spec).await?.summaries)
    }

    /// One page of the rows without documents, and their total, with the rules of
    /// [`paginate`](Self::paginate).
    ///
    /// # Errors
    ///
    /// As [`paginate`](Self::paginate).
    pub async fn paginate_summaries(
        mut self,
        src: impl Source,
        page: u32,
        per_page: u32,
    ) -> Result<Page<LeafSummary>, StorageError> {
        self.spec.load = Load::Summaries;
        let (found, total) = paged(reads(&src).await?, &mut self.spec, page, per_page).await?;
        Ok(Page {
            items: found.summaries,
            total,
            page,
            per_page,
        })
    }

    /// The data form of the query, as `StorageRead::find` takes it, with `load` at
    /// `Load::Summaries`.
    #[must_use]
    pub fn into_spec(self) -> QuerySpec {
        self.spec
    }

    fn filter(mut self, filter: Filter) -> Self {
        self.spec.filters.push(filter);
        self
    }

    fn leaves(&self, found: Found) -> Vec<Leaf<T>> {
        found
            .documents
            .into_iter()
            .map(|stored| Leaf::from_stored(stored, self.convert))
            .collect()
    }
}

impl LeafQuery<Fields> {
    /// Only leaves of these content types. A filter or order on an index key then needs the key
    /// in every one of them, of the same kind.
    #[must_use]
    pub fn content_types(mut self, content_types: &[impl AsRef<str>]) -> Self {
        self.spec.content_types = Some(
            content_types
                .iter()
                .map(|handle| handle.as_ref().to_owned())
                .collect(),
        );
        self
    }
}

/// One page of a query and the total: the page first, so the query is checked completely before
/// any statement runs, then the count.
async fn paged(
    read: &dyn StorageRead,
    spec: &mut QuerySpec,
    page: u32,
    per_page: u32,
) -> Result<(Found, u64), StorageError> {
    if page == 0 {
        return Err(invalid("page starts at 1".to_owned()));
    }
    if !PER_PAGE.contains(&per_page) {
        return Err(invalid(format!(
            "per_page is {} to {}",
            PER_PAGE.start(),
            PER_PAGE.end()
        )));
    }
    spec.limit = Some(per_page);
    spec.offset = (page - 1).saturating_mul(per_page);
    let found = read.find(spec).await?;
    let total = read.count(spec).await?;
    Ok((found, total))
}

fn invalid(reason: String) -> StorageError {
    StorageError::Query(QueryError::InvalidQuery { reason })
}

#[cfg(test)]
mod tests {
    use super::super::{ScopeRule, leaves};
    use super::*;

    fn leaf(n: u8) -> LeafId {
        LeafId::from_bytes([n; 16]).expect("not nil")
    }

    fn asset(n: u8) -> AssetId {
        AssetId::from_bytes([n; 16]).expect("not nil")
    }

    #[test]
    fn every_builder_method_lands_in_the_data_form() {
        let at: laravel::time::Timestamp = "2026-12-01T12:00:00Z".parse().expect("a time");
        let scope = ReadScope::any_of(vec![ScopeRule {
            site: "demo-en".to_owned(),
            include: TreeSet::SiteTree,
            exclude: Vec::new(),
            content_types: None,
        }]);
        let spec = leaves()
            .site("demo-en")
            .published()
            .working_draft()
            .include_absent()
            .content_types(&["article", "page"])
            .ids(&[leaf(1), leaf(2)])
            .descendants_of(leaf(3))
            .within(scope)
            .where_eq("title", "Hello")
            .where_in("kind", ["a", "b"])
            .where_gt("rank", 1)
            .where_gte("rank", 2.5)
            .where_lt("rank", 9_i64)
            .where_lte("rank", 8_u32)
            .where_between("seen_at", at, at)
            .where_null("note")
            .where_not_null("code")
            .where_rel("owner", leaf(4))
            .where_rel_any("friends", &[leaf(5), leaf(6)])
            .where_asset("picture", asset(7))
            .references_leaf(leaf(8))
            .references_asset(asset(9))
            .where_eq("flag", true)
            .where_status(&[Status::Draft, Status::Changed])
            .matching("winter sale")
            .order_by("-published_at")
            .order_by("title")
            .order_by_system(SystemKey::Position, true)
            .limit(20)
            .offset(40)
            .with_child_count()
            .with_values(&["published_at", "category"])
            .into_spec();

        assert_eq!(spec.site.as_deref(), Some("demo-en"));
        assert_eq!(spec.variant, Variant::Draft);
        assert!(spec.include_absent);
        assert_eq!(
            spec.content_types,
            Some(vec!["article".to_owned(), "page".to_owned()])
        );
        assert_eq!(spec.ids, Some(vec![leaf(1), leaf(2)]));
        assert!(matches!(spec.tree, Some(TreeSet::DescendantsOf(id)) if id == leaf(3)));
        let rules = spec.scope.rules().expect("a restricted scope");
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].site, "demo-en");
        assert!(matches!(rules[0].include, TreeSet::SiteTree));
        let text = |value: &str| IndexValue::Text(value.to_owned());
        let key = String::from;
        assert_eq!(
            spec.filters,
            [
                Filter::Eq(key("title"), text("Hello")),
                Filter::In(key("kind"), vec![text("a"), text("b")]),
                Filter::Gt(key("rank"), IndexValue::Number(1.0)),
                Filter::Gte(key("rank"), IndexValue::Number(2.5)),
                Filter::Lt(key("rank"), IndexValue::Number(9.0)),
                Filter::Lte(key("rank"), IndexValue::Number(8.0)),
                Filter::Between(
                    key("seen_at"),
                    IndexValue::DateTime(at),
                    IndexValue::DateTime(at)
                ),
                Filter::Null(key("note")),
                Filter::NotNull(key("code")),
                Filter::Rel {
                    field: Some(key("owner")),
                    targets: vec![leaf(4)],
                },
                Filter::Rel {
                    field: Some(key("friends")),
                    targets: vec![leaf(5), leaf(6)],
                },
                Filter::Asset {
                    field: Some(key("picture")),
                    asset: asset(7),
                },
                Filter::Rel {
                    field: None,
                    targets: vec![leaf(8)],
                },
                Filter::Asset {
                    field: None,
                    asset: asset(9),
                },
                Filter::Eq(key("flag"), IndexValue::Bool(true)),
            ]
        );
        assert_eq!(spec.statuses, Some(vec![Status::Draft, Status::Changed]));
        assert_eq!(spec.matching.as_deref(), Some("winter sale"));
        assert_eq!(
            spec.order,
            [
                OrderKey {
                    by: OrderBy::Key(key("published_at")),
                    descending: true,
                },
                OrderKey {
                    by: OrderBy::Key(key("title")),
                    descending: false,
                },
                OrderKey {
                    by: OrderBy::System(SystemKey::Position),
                    descending: true,
                },
            ]
        );
        assert_eq!(spec.limit, Some(20));
        assert_eq!(spec.offset, 40);
        assert_eq!(spec.load, Load::Summaries);
        assert!(spec.child_count);
        assert_eq!(spec.values, ["published_at", "category"]);
    }

    #[test]
    fn a_new_query_reads_published_leaves_of_its_content_type_without_restriction() {
        let spec = LeafQuery::new(Some("article"), |fields| fields).into_spec();

        assert_eq!(spec.site, None);
        assert_eq!(spec.variant, Variant::Live);
        assert!(!spec.include_absent);
        assert_eq!(spec.content_types, Some(vec!["article".to_owned()]));
        assert_eq!(spec.ids, None);
        assert!(spec.tree.is_none());
        assert!(spec.scope.rules().is_none());
        assert!(spec.filters.is_empty());
        assert_eq!(spec.statuses, None);
        assert_eq!(spec.matching, None);
        assert!(spec.order.is_empty());
        assert_eq!(spec.limit, None);
        assert_eq!(spec.offset, 0);
        assert!(!spec.child_count);
        assert!(spec.values.is_empty());
        assert_eq!(leaves().into_spec().content_types, None);
    }

    #[test]
    fn the_last_tree_method_wins() {
        let tree = |query: LeafQuery<Fields>| format!("{:?}", query.into_spec().tree);

        assert_eq!(
            tree(leaves().in_tree(TreeSet::DataTree).children_of(leaf(1))),
            format!("{:?}", Some(TreeSet::ChildrenOf(ParentRef::Leaf(leaf(1)))))
        );
        assert_eq!(
            tree(leaves().children_of(leaf(1)).descendants_of(leaf(2))),
            format!("{:?}", Some(TreeSet::DescendantsOf(leaf(2))))
        );
        assert_eq!(
            tree(
                leaves()
                    .descendants_of(leaf(2))
                    .child_of(ParentRef::DataRoot)
            ),
            format!("{:?}", Some(TreeSet::ChildrenOf(ParentRef::DataRoot)))
        );
        assert_eq!(
            tree(
                leaves()
                    .child_of(ParentRef::SiteRoot)
                    .in_tree(TreeSet::SubtreeOf(leaf(3)))
            ),
            format!("{:?}", Some(TreeSet::SubtreeOf(leaf(3))))
        );
    }

    #[test]
    fn options_that_name_a_set_replace_and_filters_and_orders_add_up() {
        let spec = leaves()
            .site("demo-en")
            .site("demo-nl")
            .ids(&[leaf(1)])
            .ids(&[leaf(2)])
            .content_types(&["page"])
            .content_types(&["article"])
            .where_status(&[Status::Draft])
            .where_status(&[Status::Published])
            .with_values(&["a"])
            .with_values(&["b"])
            .matching("one")
            .matching("two")
            .limit(5)
            .limit(7)
            .where_null("a")
            .where_null("b")
            .order_by("a")
            .order_by("-b")
            .into_spec();

        assert_eq!(spec.site.as_deref(), Some("demo-nl"));
        assert_eq!(spec.ids, Some(vec![leaf(2)]));
        assert_eq!(spec.content_types, Some(vec!["article".to_owned()]));
        assert_eq!(spec.statuses, Some(vec![Status::Published]));
        assert_eq!(spec.values, ["b"]);
        assert_eq!(spec.matching.as_deref(), Some("two"));
        assert_eq!(spec.limit, Some(7));
        assert_eq!(spec.filters.len(), 2);
        assert_eq!(spec.order.len(), 2);
    }
}
