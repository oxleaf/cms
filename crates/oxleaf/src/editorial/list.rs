//! The list panel read `leaf_list`: the rows of one list panel on one site, searched, filtered,
//! sorted and paged inside the statements, each with the values of the panel's columns.
//!
//! The rows are the direct children of the panel's `from` that have its content type, as working
//! drafts, placeholders included: a leaf without a document on the site is listed with the status
//! `disabled`, its title from the first site of the group where it has one, and no column values.
//! The values come from the read form of each working draft on the page, read in a second
//! statement by id, so a column need not be an indexed field.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Status;
use super::read::{LeafSummary, Paging, VIEW, Visible, row, site_of, with_schedules};
use crate::action::{Error, ErrorData, ErrorKind, Handle, Read, ReadCx, ReadMeta};
use crate::auth::{LeafAction, ViewFilter};
use crate::id::LeafId;
use crate::query::{LeafQuery, Page, SystemKey, leaves};
use crate::schema::{FieldDef, FieldKind, Fields, PanelDef, PanelKind, PanelRoot};
use crate::site::Site;
use crate::storage::{LocalizationState, ParentRef};

/// The page size of `leaf_list` when the input leaves it out.
const PER_PAGE: u32 = 20;

/// The largest page size `leaf_list` takes.
const MAX_PER_PAGE: u32 = 100;

/// The longest search text, in Unicode scalar values.
const MAX_QUERY_CHARS: usize = 200;

/// The column and sort key that means the leaf's title, and the column of its status.
const TITLE: &str = "title";
const STATUS: &str = "status";

/// The input of `leaf_list`: one page of the rows of a list panel on a site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeafList {
    /// The handle of the site to list on.
    pub site: Handle,
    /// The handle of a list panel of the site's group.
    pub panel: Handle,
    /// Only rows whose title or indexed text matches: every word must match the start of a word.
    #[serde(default)]
    #[schemars(length(max = 200))]
    pub q: Option<String>,
    /// Only rows with this status on the site.
    #[serde(default)]
    pub status: Option<Status>,
    /// A filter field of the panel (an indexed select or single relation among its columns) to the
    /// value a row must hold: an option value, or a leaf id.
    #[serde(default)]
    pub filters: BTreeMap<String, Value>,
    /// `title` or a sortable column of the panel, with `-` in front for descending. The panel's own
    /// sort when absent.
    #[serde(default)]
    #[schemars(length(max = 65))]
    pub sort: Option<String>,
    /// From 1; 1 when absent.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub page: Option<u32>,
    /// 20 when absent; at most 100.
    #[serde(default)]
    #[schemars(range(min = 1, max = 100))]
    pub per_page: Option<u32>,
}

/// One row of a list panel: the leaf as a list row, and the values of the panel's columns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct LeafListRow {
    /// The leaf as a list row; its members sit at the top level of the row.
    #[serde(flatten)]
    pub summary: LeafSummary,
    /// Each column of the panel other than `title` and `status`: the field's value in the read form
    /// of the working draft, in the stored shape (a relation as its leaf id). `{}` without a
    /// document on the site.
    pub columns: Fields,
}

/// `leaf_list`: the reader holds the panel on the site.
impl Read for LeafList {
    type Output = Page<LeafListRow>;
    const META: ReadMeta = ReadMeta {
        name: "leaf_list",
        struct_name: "LeafList",
        title: "List the rows of a list panel",
        description: "Lists the rows of a list panel on a site: the panel's direct children of \
                      its content type as working drafts, also those without a document on the \
                      site (status disabled), each with the values of the panel's columns. \
                      Search with q, filter with status and filters (a filter field to an \
                      option value or a leaf id), sort by title or a sortable column (- for \
                      descending; the panel's sort by default); 20 per page by default, at most \
                      100.",
        needs: VIEW,
        user_only: false,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<Page<LeafListRow>, Error> {
        let paging = Paging::checked(self.page, self.per_page, PER_PAGE, MAX_PER_PAGE)?;
        if self
            .q
            .as_deref()
            .is_some_and(|q| q.chars().count() > MAX_QUERY_CHARS)
        {
            return Err(Error::invalid_input(
                "/q",
                "range",
                format!("q holds at most {MAX_QUERY_CHARS} characters."),
            ));
        }
        let site = site_of(cx, &self.site)?;
        let schema = cx.schema();
        let panel = schema
            .panels(site.site_group())
            .iter()
            .find(|def| def.handle == self.panel.as_str())
            .ok_or_else(|| Error::not_found("panel", self.panel.as_str()))?;
        if panel.kind != PanelKind::List {
            return Err(Error::invalid_input(
                "/panel",
                "enum",
                format!("The panel {} is not a list panel.", self.panel),
            ));
        }
        let visible = Visible::of(cx, site.handle()).await?;
        let holds = match &visible.filter {
            ViewFilter::All => true,
            ViewFilter::Panels(panels) => panels.contains(&panel.handle),
            ViewFilter::Nothing => false,
        };
        if !holds {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                format!(
                    "The principal may not view the panel {} on the site {}.",
                    panel.handle,
                    site.handle()
                ),
                ErrorData::PermissionDenied {
                    permission: Some(LeafAction::View.as_str().to_owned()),
                    site: Some(site.handle().to_owned()),
                    reason: None,
                },
            ));
        }
        let content_type = panel.content_type.as_deref().ok_or_else(|| {
            Error::new(
                ErrorKind::Internal,
                format!("the list panel {} has no content type", panel.handle),
                ErrorData::None,
            )
        })?;

        let mut query = leaves()
            .site(site.handle())
            .working_draft()
            .include_absent()
            .content_types(&[content_type]);
        query = sorted(query, cx, panel, self.sort.as_deref())?;
        query = filtered(query, cx, panel, &self.filters)?;
        if let Some(q) = self.q {
            query = query.matching(q);
        }
        if let Some(status) = self.status {
            query = query.where_status(&[status]);
        }
        if visible.filter == ViewFilter::All {
            query = query.with_child_count();
        }
        let paths =
            crate::site::panel_paths::load(&mut cx.reader().exec(), site.site_group()).await?;
        let parent = match schema
            .resolve_panel(site.site_group(), &panel.handle, &paths)
            .and_then(|resolved| resolved.root)
        {
            Some(PanelRoot::Leaf(root)) => ParentRef::Leaf(root),
            Some(PanelRoot::Data) => ParentRef::DataRoot,
            None => return Ok(paging.page(Vec::new(), 0)),
        };
        let page = query
            .child_of(parent)
            .paginate_summaries(cx.source(), paging.page, paging.per_page)
            .await?;

        let mut columns = columns_of(cx, site, panel, content_type, &page.items).await?;
        let leaves: Vec<_> = page.items.iter().collect();
        let has_children = visible.has_children(cx, site.handle(), &leaves).await?;
        let mut items: Vec<LeafListRow> = page
            .items
            .iter()
            .zip(has_children)
            .map(|(stored, has_children)| LeafListRow {
                summary: row(cx, site, stored, has_children),
                columns: columns.remove(&stored.id).unwrap_or_default(),
            })
            .collect();
        with_schedules(cx, items.iter_mut().map(|item| &mut item.summary)).await?;
        Ok(paging.page(items, page.total))
    }
}

/// The query ordered by `sort`, else by the panel's own sort, then by position.
///
/// # Errors
///
/// `InvalidInput` with the code `enum` at `/sort` for a key that is neither a sortable column of
/// the panel nor the panel's own sort key.
fn sorted(
    query: LeafQuery<Fields>,
    cx: &ReadCx<'_>,
    panel: &PanelDef,
    sort: Option<&str>,
) -> Result<LeafQuery<Fields>, Error> {
    let own = panel.sort.as_deref().unwrap_or(TITLE);
    let sort = sort.unwrap_or(own);
    let (key, descending) = match sort.strip_prefix('-') {
        Some(key) => (key, true),
        None => (sort, false),
    };
    let allowed = panel.sortable_columns(cx.schema()).contains(&key)
        || own.strip_prefix('-').unwrap_or(own) == key;
    if !allowed {
        return Err(Error::invalid_input(
            "/sort",
            "enum",
            format!("The panel {} cannot be sorted by {key}.", panel.handle),
        ));
    }
    let query = if key == TITLE {
        query.order_by_system(SystemKey::Title, descending)
    } else {
        query.order_by(sort)
    };
    Ok(query.order_by_system(SystemKey::Position, false))
}

/// The query restricted by each filter of the input.
///
/// # Errors
///
/// `InvalidInput` at `/filters/<key>`: `unknown_field` for a key that is not a filter field of the
/// panel, `type` for a value that is not a string, `enum` for a value that is not an option of a
/// select, `format` for a value of a relation that is not a leaf id.
fn filtered(
    mut query: LeafQuery<Fields>,
    cx: &ReadCx<'_>,
    panel: &PanelDef,
    filters: &BTreeMap<String, Value>,
) -> Result<LeafQuery<Fields>, Error> {
    let fields: Vec<&FieldDef> = panel.filter_fields(cx.schema());
    for (key, value) in filters {
        let at = format!("/filters/{}", key.replace('~', "~0").replace('/', "~1"));
        let Some(field) = fields.iter().find(|field| field.handle == *key) else {
            return Err(Error::invalid_input(
                &at,
                "unknown_field",
                format!("The panel {} has no filter {key}.", panel.handle),
            ));
        };
        let Some(text) = value.as_str() else {
            return Err(Error::invalid_input(
                &at,
                "type",
                format!("The filter {key} takes a string."),
            ));
        };
        query = match &field.kind {
            FieldKind::Select { options, .. } => {
                if !options.iter().any(|option| option.value == text) {
                    return Err(Error::invalid_input(
                        &at,
                        "enum",
                        format!("{text:?} is not an option of {key}."),
                    ));
                }
                query.where_eq(key.as_str(), text)
            }
            _ => {
                let leaf: LeafId = text.parse().map_err(|_| {
                    Error::invalid_input(
                        &at,
                        "format",
                        format!("The filter {key} takes a leaf id."),
                    )
                })?;
                query.where_rel(key.as_str(), leaf)
            }
        };
    }
    Ok(query)
}

/// For each stored row with a document on the site, the values of the panel's columns other than
/// `title` and `status`, from the read form of its working draft.
async fn columns_of(
    cx: &ReadCx<'_>,
    site: &Site,
    panel: &PanelDef,
    content_type: &str,
    stored: &[crate::storage::LeafSummary],
) -> Result<HashMap<LeafId, Fields>, Error> {
    let columns: Vec<&str> = panel
        .columns
        .iter()
        .map(String::as_str)
        .filter(|column| *column != TITLE && *column != STATUS)
        .collect();
    let ids: Vec<LeafId> = stored
        .iter()
        .filter(|row| row.state != LocalizationState::Absent)
        .map(|row| row.id)
        .collect();
    if columns.is_empty() || ids.is_empty() {
        return Ok(HashMap::new());
    }
    let documents = leaves()
        .site(site.handle())
        .working_draft()
        .content_types(&[content_type])
        .ids(&ids)
        .get(cx.source())
        .await?;
    let schema = cx.schema();
    Ok(documents
        .into_iter()
        .map(|leaf| {
            let read = schema
                .read(content_type, &leaf.fields)
                .unwrap_or_else(|_| leaf.fields.clone());
            let values = columns
                .iter()
                .filter_map(|column| {
                    read.get(*column)
                        .map(|value| ((*column).to_owned(), value.clone()))
                })
                .collect();
            (leaf.id, values)
        })
        .collect())
}
