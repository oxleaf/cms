//! Queries in their data form: `StorageRead::find` and `count` on both databases.
//!
//! A query is checked completely before any statement runs: `SiteRequired`, `UnknownSite`,
//! `UnknownContentType`, then every filter (`UnknownField`, `NotIndexed`, `TypeMismatch`), every
//! order key (`UnknownField`, `NotIndexed`, `NotSortable`) and every key of `values`, then the
//! limits and variant rules (`InvalidQuery`), and last `IndexStale`, which reads
//! `oxleaf_index_state` again before it fails.
//!
//! One statement selects, filters, orders and cuts the summaries: published and working-draft reads
//! with their placeholders, filters on the typed index rows and on the relation index (a leaf
//! appears at most once), the order keys (missing values last through an explicit `IS NULL` term,
//! `seq` last), tree sets and the read scope; `values` join the index and relation rows of the page
//! to that statement. A document read adds one statement for the documents. Deciding whether an
//! index key may be used reads `oxleaf_index_state` at most once per process while the scope stays
//! current, as uncounted bookkeeping. No statement evaluates a condition on the JSON of a document.

use std::collections::BTreeMap;

use laravel::time::Timestamp;

use laravel::db::{FromRow, Row, Value};

use super::exec::{Exec, Shared};
use super::limits::{
    MAX_IDS, MAX_IN_VALUES, MAX_ORDER_KEYS, MAX_SEARCH_QUERY_CHARS, MAX_SEARCH_QUERY_TOKENS,
    MAX_TEXT_INDEX_CHARS,
};
use super::rows::{self, SUMMARY_COLUMNS, SUMMARY_FROM};
use super::{
    Backend, Document, IndexKind, IndexValue, LeafSummary, ParentRef, StorageError, StoredLeaf,
    Variant, index_state,
};
use crate::id::LeafId;
use crate::query::{
    Filter, Found, Load, OrderBy, QueryError, QuerySpec, ReadScope, ScopeRule, SystemKey, TreeSet,
};
use crate::schema::{FieldDef, FieldKind};

/// A statement's bound parameters while its text is built: each `bind` returns the placeholder
/// of the value it appended. It owns its values, so the text can be built from borrowed parts.
pub(crate) struct Statement {
    backend: Backend,
    pub(crate) binds: Vec<Value<'static>>,
}

impl Statement {
    pub(crate) fn new(backend: Backend) -> Statement {
        Statement {
            backend,
            binds: Vec::new(),
        }
    }

    /// Appends a parameter and returns its placeholder.
    pub(crate) fn bind(&mut self, value: impl Into<Value<'static>>) -> String {
        self.binds.push(value.into());
        format!("${}", self.binds.len())
    }

    /// `IN (…)` over the values, or `None` when there are none (the condition is then false).
    pub(crate) fn list<T: Into<Value<'static>>>(
        &mut self,
        items: impl IntoIterator<Item = T>,
    ) -> Option<String> {
        let placeholders: Vec<String> = items.into_iter().map(|item| self.bind(item)).collect();
        (!placeholders.is_empty()).then(|| format!("IN ({})", placeholders.join(", ")))
    }
}

/// A value that several parts of a statement may name, bound the first time one does: Postgres
/// refuses a statement with a text parameter that its text never names, because the framework sends
/// a text parameter without a type and nothing in the statement gives it one.
pub(crate) struct BindOnce {
    value: Value<'static>,
    placeholder: Option<String>,
}

impl BindOnce {
    pub(crate) fn new(value: impl Into<Value<'static>>) -> BindOnce {
        BindOnce {
            value: value.into(),
            placeholder: None,
        }
    }

    /// The value's placeholder, appending the value to `st` the first time.
    pub(crate) fn get(&mut self, st: &mut Statement) -> String {
        match &self.placeholder {
            Some(placeholder) => placeholder.clone(),
            None => {
                let placeholder = st.bind(self.value.clone());
                self.placeholder = Some(placeholder.clone());
                placeholder
            }
        }
    }
}

/// A condition that is never true.
pub(crate) const NOTHING: &str = "1 = 0";

/// `<column> IN (…)`, or a false condition for no values.
pub(crate) fn in_list<T: Into<Value<'static>>>(
    st: &mut Statement,
    column: &str,
    items: impl IntoIterator<Item = T>,
) -> String {
    match st.list(items) {
        Some(list) => format!("{column} {list}"),
        None => NOTHING.to_owned(),
    }
}

/// The `LIMIT`/`OFFSET` clause; the numbers are written into the text (they are integers).
pub(crate) fn limit_clause(backend: Backend, limit: Option<u32>, offset: u32) -> String {
    match (limit, offset, backend) {
        (None, 0, _) => String::new(),
        (Some(limit), 0, _) => format!(" LIMIT {limit}"),
        (Some(limit), offset, _) => format!(" LIMIT {limit} OFFSET {offset}"),
        (None, offset, Backend::Postgres) => format!(" OFFSET {offset}"),
        (None, offset, Backend::Sqlite) => format!(" LIMIT -1 OFFSET {offset}"),
    }
}

/// A parent set has the same limit as an id list, also inside a scope.
pub(crate) fn check_tree_sets(
    tree: Option<&TreeSet>,
    scope: &ReadScope,
) -> Result<(), StorageError> {
    let scoped = scope
        .rules()
        .into_iter()
        .flatten()
        .flat_map(|rule| std::iter::once(&rule.include).chain(&rule.exclude));
    if tree
        .into_iter()
        .chain(scoped)
        .any(|tree| matches!(tree, TreeSet::ChildrenOfAny(ids) if ids.len() > MAX_IDS))
    {
        return Err(invalid(format!(
            "children_of_any takes at most {MAX_IDS} identifiers"
        )));
    }
    Ok(())
}

/// Membership of a leaf in a tree set, evaluated on parent and lineage so it holds for
/// placeholders too. An unknown or trashed leaf contributes nothing to a named set.
fn tree_condition(st: &mut Statement, set: &TreeSet, leaf: &str) -> String {
    // The lineage of a named leaf outside the trash (with a suffix), or NULL.
    fn lineage(st: &mut Statement, leaf: LeafId, suffix: &str) -> String {
        format!(
            "(SELECT t.lineage{suffix} FROM oxleaf_leaves t WHERE t.id = {} AND t.trashed_in IS NULL)",
            st.bind(leaf)
        )
    }
    match set {
        TreeSet::All => "1 = 1".to_owned(),
        TreeSet::SiteTree => format!("{leaf}.area = 'site'"),
        TreeSet::DataTree => format!("{leaf}.area = 'data'"),
        TreeSet::Leaf(id) => format!("{leaf}.id = {}", st.bind(*id)),
        TreeSet::ChildrenOf(ParentRef::SiteRoot) => {
            format!("({leaf}.parent_id IS NULL AND {leaf}.area = 'site')")
        }
        TreeSet::ChildrenOf(ParentRef::DataRoot) => {
            format!("({leaf}.parent_id IS NULL AND {leaf}.area = 'data')")
        }
        TreeSet::ChildrenOf(ParentRef::Leaf(parent)) => format!(
            "{leaf}.parent_id = (SELECT t.id FROM oxleaf_leaves t WHERE t.id = {} \
             AND t.trashed_in IS NULL)",
            st.bind(*parent)
        ),
        TreeSet::ChildrenOfAny(parents) => {
            let Some(ids) = st.list(parents.iter().copied()) else {
                return NOTHING.to_owned();
            };
            format!(
                "{leaf}.parent_id IN (SELECT t.id FROM oxleaf_leaves t WHERE t.id {ids} AND t.trashed_in IS NULL)"
            )
        }
        TreeSet::DescendantsOf(id) => {
            let low = lineage(st, *id, "");
            let high = lineage(st, *id, " || '~'");
            format!("({leaf}.lineage > {low} AND {leaf}.lineage < {high})")
        }
        TreeSet::SubtreeOf(id) => {
            let low = lineage(st, *id, "");
            let high = lineage(st, *id, " || '~'");
            format!("({leaf}.lineage >= {low} AND {leaf}.lineage < {high})")
        }
    }
}

/// The condition of a read scope over the localization `c` and its leaf `leaf`, for reads on the
/// given sites; `None` for no restriction. A leaf on site `S` is in scope when a rule for `S` has
/// it in `include`, in none of `exclude`, and of one of its content types when given.
pub(crate) fn scope_condition(
    st: &mut Statement,
    scope: &ReadScope,
    sites: &[&str],
    leaf: &str,
) -> Option<String> {
    let rules = scope.rules()?;
    let rules: Vec<String> = rules
        .iter()
        .filter(|rule| sites.contains(&rule.site.as_str()))
        .map(|rule| rule_condition(st, rule, leaf))
        .collect();
    if rules.is_empty() {
        return Some(NOTHING.to_owned());
    }
    Some(format!("({})", rules.join(" OR ")))
}

fn rule_condition(st: &mut Statement, rule: &ScopeRule, leaf: &str) -> String {
    let mut parts = vec![
        format!("c.site = {}", st.bind(rule.site.clone())),
        tree_condition(st, &rule.include, leaf),
    ];
    for set in &rule.exclude {
        // An excluded set that is NULL (an unknown leaf) excludes nothing.
        parts.push(format!(
            "NOT COALESCE({}, {NOTHING})",
            tree_condition(st, set, leaf)
        ));
    }
    if let Some(content_types) = &rule.content_types {
        parts.push(in_list(st, "c.content_type", content_types.iter().cloned()));
    }
    format!("({})", parts.join(" AND "))
}

/// The terms of a search query: its first 16 tokens, and the key of the whole query.
pub(crate) struct Terms {
    pub(crate) tokens: Vec<String>,
    pub(crate) key: String,
}

impl Terms {
    /// The terms of `q`; `InvalidQuery` for more than 200 scalar values.
    pub(crate) fn parse(q: &str) -> Result<Terms, StorageError> {
        if q.chars().count() > MAX_SEARCH_QUERY_CHARS {
            return Err(invalid(format!(
                "a search query holds at most {MAX_SEARCH_QUERY_CHARS} characters"
            )));
        }
        let mut tokens = crate::search::tokens(q);
        let key = tokens.join(" ");
        tokens.truncate(MAX_SEARCH_QUERY_TOKENS);
        Ok(Terms { tokens, key })
    }
}

/// Which columns of a search document a query token may match in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Profile {
    /// Title and text: `search_leaves` and `matching`.
    Leaves,
    /// Title and extra: `AssetProfile::Palette`.
    Palette,
    /// Title and text: `AssetProfile::Library`.
    Library,
}

/// The join of `oxleaf_search` (unaliased, so SQLite's `MATCH` can name it) to the search
/// document `sd`.
pub(crate) fn search_join(backend: Backend) -> &'static str {
    match backend {
        Backend::Postgres => "JOIN oxleaf_search ON oxleaf_search.doc_id = sd.id",
        Backend::Sqlite => "JOIN oxleaf_search ON oxleaf_search.rowid = sd.id",
    }
}

/// The condition that the search document matches every token in a column of the profile: on
/// Postgres a `tsquery` of prefix terms joined by `&`, cast from text; on SQLite an FTS5 `MATCH` of
/// prefix terms joined by `AND` with a column filter. A token consists of letters and digits only,
/// so neither form needs escaping.
pub(crate) fn match_condition(st: &mut Statement, terms: &Terms, profile: Profile) -> String {
    match st.backend {
        Backend::Postgres => {
            let all = terms
                .tokens
                .iter()
                .map(|token| format!("'{token}':*"))
                .collect::<Vec<_>>()
                .join(" & ");
            let mut condition =
                format!("oxleaf_search.all_tsv @@ CAST({} AS tsquery)", st.bind(all));
            // `all_tsv` holds the extra column of an asset too: check each token's columns.
            let other = match profile {
                Profile::Leaves => return condition,
                Profile::Palette => "extra_tsv",
                Profile::Library => "text_tsv",
            };
            for token in &terms.tokens {
                let term = st.bind(format!("'{token}':*"));
                condition.push_str(&format!(
                    " AND (oxleaf_search.title_tsv @@ CAST({term} AS tsquery) \
                     OR oxleaf_search.{other} @@ CAST({term} AS tsquery))"
                ));
            }
            condition
        }
        Backend::Sqlite => {
            let columns = match profile {
                Profile::Leaves | Profile::Library => "c_title c_text",
                Profile::Palette => "c_title c_extra",
            };
            let expression = terms
                .tokens
                .iter()
                .map(|token| format!("{{{columns}}} : \"{token}\"*"))
                .collect::<Vec<_>>()
                .join(" AND ");
            format!("oxleaf_search MATCH {}", st.bind(expression))
        }
    }
}

/// The match tier as a number (0 `Exact`, 1 `Prefix`, 2 `Title`, 3 `Text`), computed in the
/// statement the same way on both databases.
pub(crate) fn tier_expression(st: &mut Statement, terms: &Terms) -> String {
    let key = st.bind(terms.key.clone());
    let chars = terms.key.chars().count();
    let title = match st.backend {
        Backend::Postgres => {
            let all = terms
                .tokens
                .iter()
                .map(|token| format!("'{token}':*"))
                .collect::<Vec<_>>()
                .join(" & ");
            format!(
                "oxleaf_search.title_tsv @@ CAST({} AS tsquery)",
                st.bind(all)
            )
        }
        // The title column holds storage's tokens separated by single spaces, so a title token
        // starts with `token` exactly when " <title>" contains " <token>".
        Backend::Sqlite => terms
            .tokens
            .iter()
            .map(|token| {
                format!(
                    "instr(' ' || oxleaf_search.c_title, {}) > 0",
                    st.bind(format!(" {token}"))
                )
            })
            .collect::<Vec<_>>()
            .join(" AND "),
    };
    format!(
        "CASE WHEN sd.title_key = {key} THEN 0 WHEN substr(sd.title_key, 1, {chars}) = {key} \
         THEN 1 WHEN {title} THEN 2 ELSE 3 END"
    )
}

/// The tier of a stored tier number, from the column `tier`.
pub(crate) fn tier_of(row: &Row) -> laravel::Result<crate::search::MatchTier> {
    use crate::search::MatchTier;
    Ok(match row.try_get::<i64>("tier")? {
        0 => MatchTier::Exact,
        1 => MatchTier::Prefix,
        2 => MatchTier::Title,
        _ => MatchTier::Text,
    })
}

fn query(error: QueryError) -> StorageError {
    StorageError::Query(error)
}

pub(crate) fn invalid(reason: String) -> StorageError {
    query(QueryError::InvalidQuery { reason })
}

/// What a query is checked for: `count` ignores order, limit, offset, the terminal and what a
/// summary is filled with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Find,
    Count,
}

/// A typed index table, by the kind of its values.
const fn table(kind: IndexKind) -> &'static str {
    match kind {
        IndexKind::Text => "oxleaf_index_text",
        IndexKind::Number => "oxleaf_index_number",
        IndexKind::Bool => "oxleaf_index_bool",
        IndexKind::DateTime => "oxleaf_index_datetime",
    }
}

const fn kind_name(kind: IndexKind) -> &'static str {
    match kind {
        IndexKind::Text => "text",
        IndexKind::Number => "number",
        IndexKind::Bool => "boolean",
        IndexKind::DateTime => "date-time",
    }
}

/// A filter on a typed index table, checked.
#[derive(Clone, Debug)]
enum Op {
    Eq(IndexValue),
    In(Vec<IndexValue>),
    Gt(IndexValue),
    Gte(IndexValue),
    Lt(IndexValue),
    Lte(IndexValue),
    Between(IndexValue, IndexValue),
    Null,
    NotNull,
}

impl Op {
    fn values(&self) -> Vec<&IndexValue> {
        match self {
            Op::Eq(value) | Op::Gt(value) | Op::Gte(value) | Op::Lt(value) | Op::Lte(value) => {
                vec![value]
            }
            Op::In(values) => values.iter().collect(),
            Op::Between(low, high) => vec![low, high],
            Op::Null | Op::NotNull => Vec::new(),
        }
    }
}

/// The operators a kind allows and how the error names them.
fn allows(kind: IndexKind, op: &Op) -> Result<(), &'static str> {
    let allowed = match kind {
        IndexKind::Text => matches!(op, Op::Eq(_) | Op::In(_) | Op::Null | Op::NotNull),
        IndexKind::Bool => matches!(op, Op::Eq(_) | Op::Null | Op::NotNull),
        IndexKind::Number | IndexKind::DateTime => true,
    };
    if allowed {
        return Ok(());
    }
    Err(match kind {
        IndexKind::Text => "text with eq, in, null or not_null",
        IndexKind::Bool => "boolean with eq, null or not_null",
        IndexKind::Number | IndexKind::DateTime => "",
    })
}

const fn value_fits(kind: IndexKind, value: &IndexValue) -> bool {
    matches!(
        (kind, value),
        (IndexKind::Text, IndexValue::Text(_))
            | (IndexKind::Number, IndexValue::Number(_))
            | (IndexKind::Bool, IndexValue::Bool(_))
            | (IndexKind::DateTime, IndexValue::DateTime(_))
    )
}

/// A checked filter.
#[derive(Clone, Debug)]
enum Condition {
    HasChildren {
        content_type: String,
        filters: Vec<Condition>,
    },
    Typed {
        kind: IndexKind,
        field: String,
        op: Op,
    },
    Refs {
        field: Option<String>,
        target_kind: &'static str,
        targets: Vec<uuid::Uuid>,
    },
}

/// A checked order key.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Order {
    Typed { kind: IndexKind, field: String },
    Relation { field: String },
    System(SystemKey),
}

/// A query after its checks.
struct Checked<'s> {
    site: &'s str,
    conditions: Vec<Condition>,
    order: Vec<(Order, bool)>,
    /// The content types whose index state the read depends on.
    indexed_types: Vec<String>,
    /// The search tokens of `matching`; `None` restricts nothing.
    terms: Option<Terms>,
}

/// The field at an index key: field handles through embedded structs only.
fn field_at<'a>(shared: &'a Shared, content_type: &str, key: &str) -> Option<&'a FieldDef> {
    let schema = &shared.schema;
    let mut segments = key.split('.');
    let mut field = schema.content_type(content_type)?.field(segments.next()?)?;
    for segment in segments {
        let FieldKind::Struct { group } = &field.kind else {
            return None;
        };
        field = schema.group(group)?.field(segment)?;
    }
    Some(field)
}

/// The content types a key is checked against; empty when the query is not restricted to any.
fn content_types(spec: &QuerySpec) -> &[String] {
    spec.content_types.as_deref().unwrap_or(&[])
}

fn unknown_field(field: &str, content_type: &str) -> QueryError {
    QueryError::UnknownField {
        field: field.to_owned(),
        content_type: content_type.to_owned(),
    }
}

/// `NotIndexed` for a field of the content type, `UnknownField` otherwise.
fn not_resolved(shared: &Shared, content_type: &str, key: &str) -> QueryError {
    match field_at(shared, content_type, key) {
        Some(_) => QueryError::NotIndexed {
            field: key.to_owned(),
            content_type: content_type.to_owned(),
        },
        None => unknown_field(key, content_type),
    }
}

/// The kind of the typed index table of a key in every content type of the query.
fn typed_kind(shared: &Shared, types: &[String], key: &str) -> Result<IndexKind, QueryError> {
    if types.is_empty() {
        // Without content types no key names an index.
        return Err(unknown_field(key, ""));
    }
    let mut kinds = Vec::with_capacity(types.len());
    for content_type in types {
        let field = shared
            .plan
            .fields(content_type)
            .iter()
            .find(|field| field.key == key);
        match field {
            Some(field) => match field.kind {
                Some(kind) => kinds.push(kind),
                None => {
                    return Err(QueryError::TypeMismatch {
                        field: key.to_owned(),
                        expected: "an indexed text, number, boolean or date-time field".to_owned(),
                    });
                }
            },
            None => return Err(not_resolved(shared, content_type, key)),
        }
    }
    let kind = kinds[0];
    if kinds.iter().any(|other| *other != kind) {
        return Err(QueryError::TypeMismatch {
            field: key.to_owned(),
            expected: kind_name(kind).to_owned(),
        });
    }
    Ok(kind)
}

/// A key of `where_rel` or `where_asset`: a relation, asset, link, embed or rich text field in
/// every content type of the query. Without content types no key names a field, as for a typed
/// filter.
fn check_reference_key(shared: &Shared, types: &[String], key: &str) -> Result<(), QueryError> {
    if types.is_empty() {
        return Err(unknown_field(key, ""));
    }
    for content_type in types {
        match field_at(shared, content_type, key) {
            Some(field)
                if matches!(
                    field.kind,
                    FieldKind::Relation { .. }
                        | FieldKind::Asset { .. }
                        | FieldKind::Link { .. }
                        | FieldKind::Embed
                        | FieldKind::RichText(_)
                ) => {}
            Some(_) => {
                return Err(QueryError::TypeMismatch {
                    field: key.to_owned(),
                    expected: "a relation, asset, link, embed or rich text field".to_owned(),
                });
            }
            None => return Err(unknown_field(key, content_type)),
        }
    }
    Ok(())
}

fn check_filter(
    shared: &Shared,
    types: &[String],
    filter: &Filter,
) -> Result<Condition, StorageError> {
    let (key, op) = match filter {
        Filter::HasChildren {
            content_type,
            filters,
        } => {
            if shared.schema.content_type(content_type).is_none() {
                return Err(StorageError::UnknownContentType {
                    content_type: content_type.clone(),
                });
            }
            let types = std::slice::from_ref(content_type);
            let filters = filters
                .iter()
                .map(|filter| check_filter(shared, types, filter))
                .collect::<Result<_, _>>()?;
            return Ok(Condition::HasChildren {
                content_type: content_type.clone(),
                filters,
            });
        }
        Filter::Eq(key, value) => (key, Op::Eq(value.clone())),
        Filter::In(key, values) => (key, Op::In(values.clone())),
        Filter::Gt(key, value) => (key, Op::Gt(value.clone())),
        Filter::Gte(key, value) => (key, Op::Gte(value.clone())),
        Filter::Lt(key, value) => (key, Op::Lt(value.clone())),
        Filter::Lte(key, value) => (key, Op::Lte(value.clone())),
        Filter::Between(key, low, high) => (key, Op::Between(low.clone(), high.clone())),
        Filter::Null(key) => (key, Op::Null),
        Filter::NotNull(key) => (key, Op::NotNull),
        Filter::Rel { field, targets } => {
            if let Some(key) = field {
                check_reference_key(shared, types, key)?;
            }
            return Ok(Condition::Refs {
                field: field.clone(),
                target_kind: "leaf",
                targets: targets.iter().map(LeafId::as_uuid).collect(),
            });
        }
        Filter::Asset { field, asset } => {
            if let Some(key) = field {
                check_reference_key(shared, types, key)?;
            }
            return Ok(Condition::Refs {
                field: field.clone(),
                target_kind: "asset",
                targets: vec![asset.as_uuid()],
            });
        }
    };
    let kind = typed_kind(shared, types, key)?;
    if op
        .values()
        .into_iter()
        .any(|value| !value_fits(kind, value))
    {
        return Err(QueryError::TypeMismatch {
            field: key.clone(),
            expected: kind_name(kind).to_owned(),
        }
        .into());
    }
    allows(kind, &op).map_err(|expected| QueryError::TypeMismatch {
        field: key.clone(),
        expected: expected.to_owned(),
    })?;
    Ok(Condition::Typed {
        kind,
        field: key.clone(),
        op,
    })
}

/// How an order key resolves in one content type, the first hit winning: a sortable index key, a
/// single relation field, a system key.
fn order_in(shared: &Shared, content_type: &str, key: &str) -> Result<Order, QueryError> {
    let indexed = shared
        .plan
        .fields(content_type)
        .iter()
        .find(|field| field.key == key);
    if let Some(field) = indexed
        && let Some(kind) = field.kind
        && !field.multi
    {
        return Ok(Order::Typed {
            kind,
            field: key.to_owned(),
        });
    }
    let field = field_at(shared, content_type, key);
    if let Some(field) = field
        && let FieldKind::Relation {
            multiple: false, ..
        } = field.kind
    {
        return Ok(Order::Relation {
            field: key.to_owned(),
        });
    }
    if let Some(system) = system_key(key) {
        return Ok(Order::System(system));
    }
    let not_sortable = indexed.is_some()
        || field.is_some_and(|field| {
            matches!(
                field.kind,
                FieldKind::Relation { multiple: true, .. } | FieldKind::Asset { .. }
            )
        });
    if not_sortable {
        return Err(QueryError::NotSortable {
            field: key.to_owned(),
        });
    }
    Err(not_resolved(shared, content_type, key))
}

fn system_key(key: &str) -> Option<SystemKey> {
    [
        SystemKey::Title,
        SystemKey::Position,
        SystemKey::Depth,
        SystemKey::Path,
        SystemKey::UpdatedAt,
        SystemKey::PublishedAt,
        SystemKey::CreatedAt,
    ]
    .into_iter()
    .find(|system| system.as_str() == key)
}

fn check_order(shared: &Shared, types: &[String], by: &OrderBy) -> Result<Order, QueryError> {
    let key = match by {
        OrderBy::System(system) => return Ok(Order::System(*system)),
        OrderBy::Key(key) => key,
    };
    if types.is_empty() {
        // Without content types only system keys resolve.
        return system_key(key)
            .map(Order::System)
            .ok_or_else(|| unknown_field(key, ""));
    }
    let mut resolved: Option<Order> = None;
    for content_type in types {
        let order = order_in(shared, content_type, key)?;
        match &resolved {
            None => resolved = Some(order),
            Some(first) if *first == order => {}
            Some(_) => {
                return Err(QueryError::InvalidQuery {
                    reason: format!(
                        "the order key {key} does not resolve the same way in every content type"
                    ),
                });
            }
        }
    }
    resolved.ok_or_else(|| unknown_field(key, ""))
}

/// A key of `values`: an index key with a typed table, or a relation or asset field.
fn check_value_key(shared: &Shared, types: &[String], key: &str) -> Result<(), QueryError> {
    for content_type in types {
        let indexed = shared
            .plan
            .fields(content_type)
            .iter()
            .find(|field| field.key == key);
        if indexed.is_some_and(|field| field.kind.is_some()) {
            continue;
        }
        match field_at(shared, content_type, key) {
            Some(field)
                if matches!(
                    field.kind,
                    FieldKind::Relation { .. } | FieldKind::Asset { .. }
                ) => {}
            Some(_) if indexed.is_some() => {
                return Err(QueryError::TypeMismatch {
                    field: key.to_owned(),
                    expected: "an indexed text, number, boolean or date-time field, or a \
                               relation or asset field"
                        .to_owned(),
                });
            }
            _ => return Err(not_resolved(shared, content_type, key)),
        }
    }
    Ok(())
}

/// Every check of a query that needs no statement, in order.
fn check<'s>(
    shared: &Shared,
    spec: &'s QuerySpec,
    purpose: Purpose,
) -> Result<Checked<'s>, StorageError> {
    let site = spec
        .site
        .as_deref()
        .ok_or(StorageError::Query(QueryError::SiteRequired))?;
    if shared.sites.site(site).is_none() {
        return Err(StorageError::UnknownSite {
            site: site.to_owned(),
        });
    }
    for content_type in content_types(spec) {
        if shared.schema.content_type(content_type).is_none() {
            return Err(StorageError::UnknownContentType {
                content_type: content_type.clone(),
            });
        }
    }
    let types = content_types(spec);

    let conditions = spec
        .filters
        .iter()
        .map(|filter| check_filter(shared, types, filter))
        .collect::<Result<Vec<_>, _>>()?;
    let order = match purpose {
        Purpose::Count => Vec::new(),
        Purpose::Find => spec
            .order
            .iter()
            .map(|key| Ok((check_order(shared, types, &key.by)?, key.descending)))
            .collect::<Result<Vec<_>, QueryError>>()
            .map_err(query)?,
    };
    if purpose == Purpose::Find {
        for key in &spec.values {
            check_value_key(shared, types, key).map_err(query)?;
        }
    }

    if purpose == Purpose::Find && spec.order.len() > MAX_ORDER_KEYS {
        return Err(invalid(format!(
            "a query has at most {MAX_ORDER_KEYS} order keys"
        )));
    }
    if spec.ids.as_ref().is_some_and(|ids| ids.len() > MAX_IDS) {
        return Err(invalid(format!("ids takes at most {MAX_IDS} identifiers")));
    }
    check_tree_sets(spec.tree.as_ref(), &spec.scope)?;
    let mut indexed_types = Vec::new();
    if order
        .iter()
        .any(|(order, _)| matches!(order, Order::Typed { .. }))
    {
        indexed_types.extend_from_slice(types);
    }
    check_conditions(&conditions, types, &mut indexed_types)?;
    if spec.variant == Variant::Live {
        let draft_only = [
            (spec.statuses.is_some(), "where_status"),
            (spec.matching.is_some(), "matching"),
            (spec.include_absent, "include_absent"),
        ];
        if let Some((_, option)) = draft_only.iter().find(|(set, _)| *set) {
            return Err(invalid(format!("{option} is only for working-draft reads")));
        }
    }
    if purpose == Purpose::Find && spec.include_absent && spec.load == Load::Documents {
        return Err(invalid(
            "include_absent is only for reads of summaries".to_owned(),
        ));
    }
    let terms = match &spec.matching {
        None => None,
        Some(q) => Some(Terms::parse(q)?).filter(|terms| !terms.tokens.is_empty()),
    };

    Ok(Checked {
        site,
        conditions,
        order,
        indexed_types,
        terms,
    })
}

/// Apply the same limits and freshness checks to field filters at every level.
fn check_conditions(
    conditions: &[Condition],
    types: &[String],
    indexed_types: &mut Vec<String>,
) -> Result<(), StorageError> {
    let mut indexed = false;
    for condition in conditions {
        match condition {
            Condition::Typed { op, .. } => {
                if matches!(op, Op::In(values) if values.len() > MAX_IN_VALUES) {
                    return Err(invalid(format!(
                        "where_in takes at most {MAX_IN_VALUES} values"
                    )));
                }
                indexed = true;
            }
            Condition::HasChildren {
                content_type,
                filters,
            } => {
                check_conditions(filters, std::slice::from_ref(content_type), indexed_types)?;
            }
            Condition::Refs { .. } => {}
        }
    }
    if indexed {
        for content_type in types {
            if !indexed_types.contains(content_type) {
                indexed_types.push(content_type.clone());
            }
        }
    }
    Ok(())
}

/// `IndexStale` for a stale content type the read filters or orders on.
async fn require_current(exec: &mut Exec<'_>, checked: &Checked<'_>) -> Result<(), StorageError> {
    for content_type in &checked.indexed_types {
        index_state::require_current(exec, content_type).await?;
    }
    Ok(())
}

/// A filter value, bound by its kind; text is cut to 255 scalar values as the index holds it.
fn bind_value(st: &mut Statement, value: &IndexValue) -> String {
    match value {
        IndexValue::Text(text) => {
            st.bind(text.chars().take(MAX_TEXT_INDEX_CHARS).collect::<String>())
        }
        IndexValue::Number(number) => st.bind(*number),
        IndexValue::Bool(flag) => st.bind(*flag),
        IndexValue::DateTime(at) => st.bind(*at),
        IndexValue::Leaf(leaf) => st.bind(*leaf),
        IndexValue::Asset(asset) => st.bind(*asset),
    }
}

/// The SQL of a checked filter over the localization `c`, reading the rows of `variant`.
fn condition_sql(
    st: &mut Statement,
    condition: &Condition,
    variant: &mut BindOnce,
    site: &str,
    spec: &QuerySpec,
    leaf: &str,
) -> String {
    match condition {
        Condition::HasChildren {
            content_type,
            filters,
        } => {
            // Each subquery has its own localization c and a distinct alias from its parent.
            // CROSS JOIN keeps SQLite on the sibling index before it looks up localizations.
            let child = if leaf == "l" { "child" } else { "l" };
            let mut parts = vec![
                format!(
                    "{child}.site_group = {leaf}.site_group AND {child}.area = {leaf}.area AND {child}.parent_id = {leaf}.id"
                ),
                format!("c.leaf_id = {child}.id"),
                format!("c.site = {}", st.bind(site.to_owned())),
                format!("c.content_type = {}", st.bind(content_type.clone())),
                visible(spec.variant).to_owned(),
            ];
            if let Some(scope) = scope_condition(st, &spec.scope, &[site], child) {
                parts.push(scope);
            }
            for filter in filters {
                parts.push(condition_sql(st, filter, variant, site, spec, child));
            }
            format!(
                "EXISTS (SELECT 1 FROM oxleaf_leaves {child} CROSS JOIN oxleaf_localizations c WHERE {})",
                parts.join(" AND ")
            )
        }
        Condition::Typed { kind, field, op } => {
            // The test on the row's value; empty for null and not_null.
            let compare = |st: &mut Statement, operator: &str, value: &IndexValue| {
                format!(" AND x.value {operator} {}", bind_value(st, value))
            };
            let test = match op {
                Op::Null | Op::NotNull => String::new(),
                Op::In(values) if values.is_empty() => return NOTHING.to_owned(),
                Op::In(values) => {
                    let list: Vec<String> =
                        values.iter().map(|value| bind_value(st, value)).collect();
                    format!(" AND x.value IN ({})", list.join(", "))
                }
                Op::Eq(value) => compare(st, "=", value),
                Op::Gt(value) => compare(st, ">", value),
                Op::Gte(value) => compare(st, ">=", value),
                Op::Lt(value) => compare(st, "<", value),
                Op::Lte(value) => compare(st, "<=", value),
                Op::Between(low, high) => {
                    let low = compare(st, ">=", low);
                    let high = compare(st, "<=", high);
                    format!("{low}{high}")
                }
            };
            let variant = variant.get(st);
            let exists = format!(
                "EXISTS (SELECT 1 FROM {} x WHERE x.leaf_id = c.leaf_id AND x.site = c.site \
                 AND x.variant = {variant} AND x.field = {}{test})",
                table(*kind),
                st.bind(field.clone())
            );
            match op {
                // No row: the document has no value for the key.
                Op::Null => format!("NOT {exists}"),
                _ => exists,
            }
        }
        Condition::Refs {
            field,
            target_kind,
            targets,
        } => {
            let Some(list) = st.list(targets.iter().copied()) else {
                return NOTHING.to_owned();
            };
            let field = match field {
                Some(field) => format!(" AND r.field_key = {}", st.bind(field.clone())),
                None => String::new(),
            };
            let variant = variant.get(st);
            format!(
                "c.leaf_id IN (SELECT r.source_leaf_id FROM oxleaf_relations r \
                 WHERE r.target_id {list} AND r.target_kind = '{target_kind}'{field} \
                 AND r.site = {} AND r.variant = {variant})",
                st.bind(site.to_owned())
            )
        }
    }
}

/// A visible document on the localization under consideration, excluding placeholders.
fn visible(variant: Variant) -> &'static str {
    match variant {
        Variant::Live => {
            "NOT c.trashed AND c.state = 'enabled' AND c.reachable AND c.live_hash IS NOT NULL"
        }
        Variant::Draft => "NOT c.trashed AND c.state <> 'absent'",
    }
}

/// The `WHERE` conditions of a query over the localization `c` and its leaf `l`.
fn conditions(
    st: &mut Statement,
    spec: &QuerySpec,
    checked: &Checked<'_>,
    variant: &mut BindOnce,
) -> Vec<String> {
    let mut all = vec![format!("c.site = {}", st.bind(checked.site.to_owned()))];
    // A placeholder has no document: it matches no filter.
    if spec.include_absent && checked.conditions.is_empty() {
        all.push("NOT c.trashed".to_owned());
    } else {
        all.push(visible(spec.variant).to_owned());
    }
    if let Some(types) = &spec.content_types {
        all.push(in_list(st, "c.content_type", types.iter().cloned()));
    }
    if let Some(ids) = &spec.ids {
        all.push(in_list(st, "c.leaf_id", ids.iter().copied()));
    }
    if let Some(tree) = &spec.tree {
        all.push(tree_condition(st, tree, "l"));
    }
    if let Some(scope) = scope_condition(st, &spec.scope, &[checked.site], "l") {
        all.push(scope);
    }
    if let Some(statuses) = &spec.statuses {
        all.push(in_list(
            st,
            "c.status",
            statuses.iter().map(|status| status.as_str()),
        ));
    }
    if let Some(terms) = &checked.terms {
        let site = st.bind(checked.site.to_owned());
        let matches = match_condition(st, terms, Profile::Leaves);
        all.push(format!(
            "c.leaf_id IN (SELECT sd.leaf_id FROM oxleaf_search_docs sd {} \
             WHERE sd.kind = 'leaf' AND sd.site = {site} AND {matches})",
            search_join(st.backend)
        ));
    }
    for condition in &checked.conditions {
        all.push(condition_sql(
            st,
            condition,
            variant,
            checked.site,
            spec,
            "l",
        ));
    }
    all
}

/// One term of an `ORDER BY` list: an expression and whether it is descending.
type OrderTerm = (String, bool);

/// The text of an `ORDER BY` list.
fn order_list(terms: &[OrderTerm]) -> String {
    terms
        .iter()
        .map(|(expression, descending)| {
            if *descending {
                format!("{expression} DESC")
            } else {
                expression.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The joins and the `ORDER BY` terms of a query: each key with missing values last through an
/// explicit `IS NULL` term, then `seq`; without keys `position`, then `seq`.
fn order_sql(
    st: &mut Statement,
    spec: &QuerySpec,
    checked: &Checked<'_>,
    variant: &mut BindOnce,
) -> (String, Vec<OrderTerm>) {
    let mut joins = String::new();
    let mut terms: Vec<OrderTerm> = Vec::new();
    if checked.order.is_empty() {
        let terms = vec![
            ("l.position".to_owned(), false),
            ("l.seq".to_owned(), false),
        ];
        return (joins, terms);
    }
    for (n, (order, descending)) in checked.order.iter().enumerate() {
        let descending = *descending;
        match order {
            Order::Typed { kind, field } => {
                let alias = format!("o{n}");
                let variant = variant.get(st);
                joins.push_str(&format!(
                    " LEFT JOIN {} {alias} ON {alias}.leaf_id = c.leaf_id AND {alias}.site = c.site \
                     AND {alias}.variant = {variant} AND {alias}.field = {} AND {alias}.ord = 0",
                    table(*kind),
                    st.bind(field.clone())
                ));
                if *kind == IndexKind::Text {
                    // The sort key, then the exact value; descending reverses both.
                    terms.push((format!("{alias}.sort_key IS NULL"), false));
                    terms.push((format!("{alias}.sort_key"), descending));
                    terms.push((format!("{alias}.value"), descending));
                } else {
                    terms.push((format!("{alias}.value IS NULL"), false));
                    terms.push((format!("{alias}.value"), descending));
                }
            }
            Order::Relation { field } => {
                // The title key of the target's row on the same site, for the same variant; a
                // target missing, in the trash or (published) without a live version has none.
                let reference = format!("r{n}");
                let target = format!("t{n}");
                let (live, key) = match spec.variant {
                    Variant::Draft => (String::new(), "title_key"),
                    Variant::Live => (
                        format!(" AND {target}.live_hash IS NOT NULL"),
                        "live_title_key",
                    ),
                };
                let variant = variant.get(st);
                joins.push_str(&format!(
                    " LEFT JOIN oxleaf_relations {reference} ON {reference}.source_leaf_id = c.leaf_id \
                     AND {reference}.site = c.site AND {reference}.variant = {variant} \
                     AND {reference}.field_key = {} AND {reference}.target_kind = 'leaf' \
                     LEFT JOIN oxleaf_localizations {target} ON {target}.leaf_id = {reference}.target_id \
                     AND {target}.site = c.site AND NOT {target}.trashed{live}",
                    st.bind(field.clone())
                ));
                terms.push((format!("{target}.{key} IS NULL"), false));
                terms.push((format!("{target}.{key}"), descending));
            }
            Order::System(system) => {
                let column = match (system, spec.variant) {
                    (SystemKey::Title, Variant::Draft) => "c.title_key",
                    (SystemKey::Title, Variant::Live) => "c.live_title_key",
                    (SystemKey::Position, _) => "l.position",
                    (SystemKey::Depth, _) => "l.depth",
                    (SystemKey::Path, _) => "c.path",
                    (SystemKey::UpdatedAt, Variant::Draft) => "dd.written_at",
                    (SystemKey::UpdatedAt, Variant::Live) => "dl.written_at",
                    (SystemKey::PublishedAt, _) => "c.published_at",
                    (SystemKey::CreatedAt, _) => "l.created_at",
                };
                terms.push((format!("{column} IS NULL"), false));
                terms.push((column.to_owned(), descending));
            }
        }
    }
    terms.push(("l.seq".to_owned(), false));
    (joins, terms)
}

/// The number of children outside the trash, the same on every site.
const CHILD_COUNT: &str = ", (SELECT count(*) FROM oxleaf_leaves k WHERE k.site_group = l.site_group \
     AND k.area = l.area AND k.parent_id = c.leaf_id AND k.trashed_in IS NULL) AS child_count";

/// `StorageRead::find`.
pub(crate) async fn find(exec: &mut Exec<'_>, spec: &QuerySpec) -> Result<Found, StorageError> {
    let shared = exec.shared();
    let backend = exec.backend();
    let checked = check(shared, spec, Purpose::Find)?;
    require_current(exec, &checked).await?;

    let mut st = Statement::new(backend);
    let mut variant = BindOnce::new(spec.variant.as_str());
    let conditions = conditions(&mut st, spec, &checked, &mut variant);
    let (joins, order) = order_sql(&mut st, spec, &checked, &mut variant);
    let columns = format!(
        "{SUMMARY_COLUMNS}{}",
        if spec.child_count { CHILD_COUNT } else { "" }
    );
    let from_where = format!("{SUMMARY_FROM}{joins} WHERE {}", conditions.join(" AND "));
    let cut = limit_clause(backend, spec.limit, spec.offset);
    let summaries = if spec.values.is_empty() {
        let sql = format!(
            "SELECT {columns} {from_where} ORDER BY {}{cut}",
            order_list(&order)
        );
        exec.fetch_all::<FoundRow>(&sql, st.binds)
            .await?
            .into_iter()
            .map(|row| row.summary)
            .collect()
    } else {
        // The page and the values of its leaves in one statement, since a summaries read is one
        // statement: the page is cut in a CTE that also selects its order terms, the value rows are
        // joined to it, and the outer order repeats the page's.
        let keys: String = order
            .iter()
            .enumerate()
            .map(|(n, (expression, _))| format!(", {expression} AS k{n}"))
            .collect();
        let outer: Vec<OrderTerm> = order
            .iter()
            .enumerate()
            .map(|(n, (_, descending))| (format!("page.k{n}"), *descending))
            .collect();
        let values = values_union(&mut st, spec, checked.site);
        let sql = format!(
            "WITH page AS MATERIALIZED (SELECT {columns}{keys} {from_where} ORDER BY {}{cut}) \
             SELECT page.*, v.field AS value_field, v.vkind AS value_kind, v.vtext AS value_text, \
             v.vnum AS value_number, v.vbool AS value_bool, v.vtime AS value_time, \
             v.vtarget AS value_target \
             FROM page LEFT JOIN ({values}) v ON v.leaf_id = page.id \
             ORDER BY {}, v.field, v.ord",
            order_list(&order),
            order_list(&outer),
        );
        let rows = exec.fetch_all(&sql, st.binds).await?;
        summaries_with_values(rows)
    };

    if spec.load == Load::Summaries || summaries.is_empty() {
        return Ok(Found {
            summaries,
            documents: Vec::new(),
        });
    }
    let mut documents = load_documents(exec, spec.variant, checked.site, &summaries).await?;
    let mut kept = Vec::with_capacity(summaries.len());
    let mut stored = Vec::with_capacity(summaries.len());
    for leaf in summaries {
        // A document removed between the two statements (outside a `Tx`) drops its row.
        if let Some((document, hash, written_at)) = documents.remove(&leaf.id.as_uuid()) {
            stored.push(StoredLeaf {
                summary: leaf.clone(),
                variant: spec.variant,
                document,
                hash,
                written_at,
            });
            kept.push(leaf);
        }
    }
    Ok(Found {
        summaries: kept,
        documents: stored,
    })
}

/// `StorageRead::count`: the rows `find` would return, ignoring order, limit and offset.
pub(crate) async fn count(exec: &mut Exec<'_>, spec: &QuerySpec) -> Result<u64, StorageError> {
    let shared = exec.shared();
    let checked = check(shared, spec, Purpose::Count)?;
    require_current(exec, &checked).await?;

    let mut st = Statement::new(exec.backend());
    let mut variant = BindOnce::new(spec.variant.as_str());
    let conditions = conditions(&mut st, spec, &checked, &mut variant);
    let sql = format!(
        "SELECT count(*) AS n FROM oxleaf_localizations c JOIN oxleaf_leaves l ON l.id = c.leaf_id \
         WHERE {}",
        conditions.join(" AND ")
    );
    let n = exec
        .fetch_optional::<i64>(&sql, st.binds)
        .await?
        .unwrap_or(0);
    Ok(u64::try_from(n).unwrap_or(0))
}

/// The documents of the variant read for the leaves of a result, by leaf: one statement.
async fn load_documents(
    exec: &mut Exec<'_>,
    variant: Variant,
    site: &str,
    summaries: &[LeafSummary],
) -> Result<BTreeMap<uuid::Uuid, (Document, String, Timestamp)>, StorageError> {
    let mut st = Statement::new(exec.backend());
    let site_sql = st.bind(site.to_owned());
    let variant_sql = st.bind(variant.as_str());
    let ids = in_list(&mut st, "d.leaf_id", summaries.iter().map(|leaf| leaf.id));
    let sql = format!(
        "SELECT d.leaf_id, d.body, d.hash, d.written_at FROM oxleaf_documents d \
         WHERE d.site = {site_sql} AND d.variant = {variant_sql} AND {ids}"
    );
    let mut documents = BTreeMap::new();
    let rows: Vec<(LeafId, serde_json::Value, String, Timestamp)> =
        exec.fetch_all(&sql, st.binds).await?;
    for (leaf, body, hash, written_at) in rows {
        let document = Document::from_value(body).map_err(|error| {
            query(QueryError::Decode {
                leaf,
                site: site.to_owned(),
                message: error.to_string(),
            })
        })?;
        documents.insert(leaf.as_uuid(), (document, hash, written_at));
    }
    Ok(documents)
}

/// A row of a summaries read: the summary, with its child count when the read selected it, and,
/// for a read with values, one value row of the leaf (none when the leaf has no value).
struct FoundRow {
    summary: LeafSummary,
    value: Option<(String, IndexValue)>,
}

impl FromRow for FoundRow {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        let columns = row.column_names();
        let mut summary = rows::summary(row)?;
        if columns.contains(&"child_count") {
            summary.child_count = Some(row.try_get("child_count")?);
        }
        let value = if columns.contains(&"value_kind") {
            value_of(row)?
        } else {
            None
        };
        Ok(FoundRow { summary, value })
    }
}

/// The value of a row of a read with values, with its field; `None` when the row has none.
fn value_of(row: &Row) -> laravel::Result<Option<(String, IndexValue)>> {
    let Some(kind) = row.try_get::<Option<String>>("value_kind")? else {
        return Ok(None);
    };
    let value = match kind.as_str() {
        "text" => IndexValue::Text(row.try_get("value_text")?),
        "number" => IndexValue::Number(row.try_get("value_number")?),
        "datetime" => IndexValue::DateTime(row.try_get("value_time")?),
        "bool" => IndexValue::Bool(row.try_get("value_bool")?),
        "leaf" => IndexValue::Leaf(row.try_get("value_target")?),
        "asset" => IndexValue::Asset(row.try_get("value_target")?),
        other => {
            return Err(laravel::Error::msg(format!(
                "an index row holds the value kind {other:?}"
            )));
        }
    };
    Ok(Some((row.try_get("value_field")?, value)))
}

/// The value rows of the leaves of the CTE `page` for the keys of `spec.values`, over the four
/// index tables and the relation index, as `(leaf_id, field, ord, vkind, vtext, vnum, vbool,
/// vtarget)`.
fn values_union(st: &mut Statement, spec: &QuerySpec, site: &str) -> String {
    let backend = st.backend;
    let site_sql = st.bind(site.to_owned());
    let variant_sql = st.bind(spec.variant.as_str());
    let keys = st
        .list(spec.values.iter().cloned())
        .unwrap_or_else(|| NOTHING.to_owned());
    let ids = "IN (SELECT page.id FROM page)";
    let (null_text, null_number, null_bool, null_time, null_uuid) = match backend {
        Backend::Postgres => (
            "CAST(NULL AS text)",
            "CAST(NULL AS double precision)",
            "CAST(NULL AS boolean)",
            "CAST(NULL AS timestamptz)",
            "CAST(NULL AS uuid)",
        ),
        Backend::Sqlite => ("NULL", "NULL", "NULL", "NULL", "NULL"),
    };
    let index = |table: &str, kind: &str, [text, number, flag, time]: [&str; 4]| {
        format!(
            "SELECT x.leaf_id AS leaf_id, x.field AS field, x.ord AS ord, '{kind}' AS vkind, \
             {text} AS vtext, {number} AS vnum, {flag} AS vbool, {time} AS vtime, \
             {null_uuid} AS vtarget \
             FROM {table} x WHERE x.site = {site_sql} AND x.variant = {variant_sql} \
             AND x.field {keys} AND x.leaf_id {ids}"
        )
    };
    let branches = [
        index(
            "oxleaf_index_text",
            "text",
            ["x.value", null_number, null_bool, null_time],
        ),
        index(
            "oxleaf_index_number",
            "number",
            [null_text, "x.value", null_bool, null_time],
        ),
        index(
            "oxleaf_index_datetime",
            "datetime",
            [null_text, null_number, null_bool, "x.value"],
        ),
        index(
            "oxleaf_index_bool",
            "bool",
            [null_text, null_number, "x.value", null_time],
        ),
        format!(
            "SELECT r.source_leaf_id, r.field_key, r.ord, r.target_kind, {null_text}, \
             {null_number}, {null_bool}, {null_time}, r.target_id FROM oxleaf_relations r \
             WHERE r.site = {site_sql} AND r.variant = {variant_sql} \
             AND r.field_key {keys} AND r.source_leaf_id {ids}"
        ),
    ];
    branches.join(" UNION ALL ")
}

/// The summaries of a read with values: the rows of one leaf are adjacent (the page's order is
/// total) and ordered by field and `ord`, so each value is appended in stored order; a leaf without
/// a value for a key has no entry for it.
fn summaries_with_values(rows: Vec<FoundRow>) -> Vec<LeafSummary> {
    let mut summaries: Vec<LeafSummary> = Vec::new();
    for row in rows {
        if summaries
            .last()
            .is_none_or(|leaf| leaf.id != row.summary.id)
        {
            summaries.push(row.summary);
        }
        let Some((field, value)) = row.value else {
            continue;
        };
        if let Some(leaf) = summaries.last_mut() {
            leaf.values.entry(field).or_default().push(value);
        }
    }
    summaries
}
