//! The reads `asset_list` and `asset_get`.
//!
//! Both need the install-wide capability `assets.view`, checked before anything is looked up. The
//! library is one per install: every asset is visible to every principal that holds it, whatever the
//! scopes of its role assignments. What differs per principal is the alt text and title it sees: one
//! member of `meta` per site it may view.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::derivatives;
use super::folder::stored_path;
use super::rows::{self, AssetRow};
use super::view::{self, AssetDetail, AssetView, Viewer};
use super::{AssetKind, AssetSettings, AssetStore, path_key};
use crate::action::{Error, ErrorData, ErrorKind, Permission, Read, ReadCx, ReadMeta};
use crate::auth::{Capability, LeafAction};
use crate::id::AssetId;
use crate::search::{AssetProfile, AssetSearch};
use crate::storage::Exec;

/// What both reads need to be listed and to run.
const NEEDS: &[Permission] = &[Permission::Capability(Capability::AssetsView)];

/// The page size of `asset_list` without `per_page`.
const PER_PAGE: u32 = 50;

/// The largest `per_page`.
const MAX_PER_PAGE: u32 = 200;

/// The input of `asset_list`: one page of the library's assets that match every filter.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssetList {
    /// Absent: every asset. `""`: the assets in the root only. A path: the assets directly in that
    /// folder, not in its subfolders.
    #[serde(default)]
    pub folder: Option<String>,
    /// A text query over the filename, the folder, and the title and alt text on any site.
    #[serde(default)]
    pub q: Option<String>,
    /// The asset's kind.
    #[serde(default, rename = "type")]
    pub kind: Option<AssetKind>,
    /// Several kinds, at least one: the assets whose kind is one of them. With `type`, both apply.
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub types: Option<Vec<AssetKind>>,
    /// A site handle: only images whose alt text on that site is empty.
    #[serde(default)]
    pub missing_alt: Option<String>,
    /// `created_at`, `filename` or `size`, each optionally with a leading `-`; `-created_at` when
    /// absent.
    #[serde(default)]
    pub sort: Option<String>,
    /// From 1; 1 when absent.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub page: Option<u32>,
    /// 50 when absent; at most 200.
    #[serde(default)]
    #[schemars(range(min = 1, max = 200))]
    pub per_page: Option<u32>,
}

/// One page of `asset_list`.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct AssetPage {
    /// The assets on this page, in the requested sort order.
    pub items: Vec<AssetView>,
    /// Every asset that matches the filters, on every page.
    pub total: u64,
    /// The number of this page, from 1.
    pub page: u32,
    /// The most assets a page holds.
    pub per_page: u32,
}

/// The input of `asset_get`: one asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssetGet {
    /// The identifier of the asset to read.
    pub asset: AssetId,
}

/// The sort keys of `asset_list`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SortKey {
    CreatedAt,
    Filename,
    Size,
}

/// `asset_list`: needs `assets.view`.
impl Read for AssetList {
    type Output = AssetPage;
    const META: ReadMeta = ReadMeta {
        name: "asset_list",
        struct_name: "AssetList",
        title: "List assets",
        description: "Lists the assets of the library: by folder, text, type or missing alt text \
                      on a site, sorted by created_at, filename or size, 50 per page. Needs the \
                      capability assets.view.",
        needs: NEEDS,
        user_only: false,
        cli: true,
        mcp: true,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<AssetPage, Error> {
        cx.access()
            .capability(cx.principal(), Capability::AssetsView, None)
            .await?;
        let page = self.page.unwrap_or(1);
        if page == 0 {
            return Err(Error::invalid_input("/page", "range", "page is from 1."));
        }
        let per_page = self.per_page.unwrap_or(PER_PAGE);
        if per_page == 0 || per_page > MAX_PER_PAGE {
            return Err(Error::invalid_input(
                "/per_page",
                "range",
                format!("per_page is from 1 to {MAX_PER_PAGE}."),
            ));
        }
        let (key, descending) = sort_of(self.sort.as_deref())?;
        if self.types.as_ref().is_some_and(Vec::is_empty) {
            return Err(Error::invalid_input(
                "/types",
                "minItems",
                "types needs at least one kind.",
            ));
        }
        let viewer = Viewer::of(cx.access(), cx.principal(), cx.sites()).await?;
        if let Some(site) = &self.missing_alt {
            if cx.sites().site(site).is_none() {
                return Err(Error::invalid_input(
                    "/missing_alt",
                    "enum",
                    format!("There is no site {site}."),
                ));
            }
            if !viewer.may_view(site) {
                return Err(Error::new(
                    ErrorKind::PermissionDenied,
                    format!("The principal may not view the site {site}."),
                    ErrorData::PermissionDenied {
                        permission: Some(LeafAction::View.as_str().to_owned()),
                        site: Some(site.clone()),
                        reason: None,
                    },
                ));
            }
        }

        let mut exec = cx.reader().exec();
        let folder_key = match self.folder.as_deref() {
            None => None,
            Some("") => Some(String::new()),
            Some(path) => match stored_path(&exec, path).await? {
                Some(_) => Some(path_key(path)),
                None => return Err(Error::not_found("folder", path)),
            },
        };
        let matches: Option<HashSet<AssetId>> = match self.q.as_deref().map(str::trim) {
            Some(q) if !q.is_empty() => Some(
                cx.storage()
                    .search_assets(&AssetSearch {
                        q: q.to_owned(),
                        profile: AssetProfile::Library,
                        limit: None,
                    })
                    .await?
                    .into_iter()
                    .map(|hit| hit.asset)
                    .collect(),
            ),
            _ => None,
        };
        let mut found = rows::library(&exec, folder_key.as_deref(), self.kind).await?;
        if let Some(types) = &self.types {
            found.retain(|row| types.contains(&row.kind()));
        }
        if let Some(matches) = &matches {
            found.retain(|row| matches.contains(&row.id));
        }
        if let Some(site) = &self.missing_alt {
            let images: Vec<AssetId> = found
                .iter()
                .filter(|row| row.kind() == AssetKind::Image)
                .map(|row| row.id)
                .collect();
            let with_alt: HashSet<AssetId> = rows::meta_of(&exec, &images)
                .await?
                .into_iter()
                .filter(|meta| &meta.site == site && !meta.alt.is_empty())
                .map(|meta| meta.asset_id)
                .collect();
            found.retain(|row| row.kind() == AssetKind::Image && !with_alt.contains(&row.id));
        }
        sort(&mut found, key, descending);

        let total = found.len() as u64;
        let skip = usize::try_from(u64::from(page - 1) * u64::from(per_page)).unwrap_or(usize::MAX);
        let shown: Vec<AssetRow> = found
            .into_iter()
            .skip(skip)
            .take(usize::try_from(per_page).unwrap_or(usize::MAX))
            .collect();
        Ok(AssetPage {
            items: view::views(&mut exec, &viewer, shown).await?,
            total,
            page,
            per_page,
        })
    }
}

/// `asset_get`: needs `assets.view`.
impl Read for AssetGet {
    type Output = AssetDetail;
    const META: ReadMeta = ReadMeta {
        name: "asset_get",
        struct_name: "AssetGet",
        title: "Get an asset",
        description: "Returns one asset of the library with its version, its URL, its alt text \
                      and title per site you may view, and its transforms. Needs the capability \
                      assets.view.",
        needs: NEEDS,
        user_only: false,
        cli: true,
        mcp: true,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<AssetDetail, Error> {
        cx.access()
            .capability(cx.principal(), Capability::AssetsView, None)
            .await?;
        let mut exec = cx.reader().exec();
        let Some(row) = rows::by_id(&exec, self.asset)
            .await?
            .filter(|row| row.trashed_at.is_none())
        else {
            return Err(Error::not_found("asset", self.asset.to_string()));
        };
        let viewer = Viewer::of(cx.access(), cx.principal(), cx.sites()).await?;
        detail(&mut exec, &viewer, row).await
    }
}

/// An asset as `asset_get` returns it, and every asset action in its output: the view of its row
/// and its transforms.
///
/// # Errors
///
/// `Unavailable` when the disk gives no URL; the storage errors of the reads.
pub(crate) async fn detail(
    exec: &mut Exec<'_>,
    viewer: &Viewer,
    row: AssetRow,
) -> Result<AssetDetail, Error> {
    let settings = laravel::resolve::<AssetSettings>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?;
    let derivative_rows = derivatives::rows_of(exec, &[row.id]).await?;
    let store = AssetStore::current().await;
    let asset = view::views(exec, viewer, vec![row.clone()])
        .await?
        .pop()
        .ok_or_else(Error::internal)?;
    let transforms =
        derivatives::transform_entries(&store, &row, &settings.transforms, &derivative_rows)
            .await?;
    Ok(AssetDetail { asset, transforms })
}

/// The sort key and its direction; `-created_at` when absent.
fn sort_of(sort: Option<&str>) -> Result<(SortKey, bool), Error> {
    let text = sort.unwrap_or("-created_at");
    let (descending, name) = match text.strip_prefix('-') {
        Some(name) => (true, name),
        None => (false, text),
    };
    let key = match name {
        "created_at" => SortKey::CreatedAt,
        "filename" => SortKey::Filename,
        "size" => SortKey::Size,
        _ => {
            return Err(Error::invalid_input(
                "/sort",
                "enum",
                "sort is created_at, filename or size, each optionally with a leading -.",
            ));
        }
    };
    Ok((key, descending))
}

/// The total order of `asset_list`: the sort key, then the filename ascending, then the folder
/// ascending without case.
fn sort(rows: &mut [AssetRow], key: SortKey, descending: bool) {
    rows.sort_by(|a, b| {
        let primary = match key {
            SortKey::CreatedAt => a.created_at.cmp(&b.created_at),
            SortKey::Filename => a.filename.cmp(&b.filename),
            SortKey::Size => a.size.cmp(&b.size),
        };
        let primary = if descending {
            primary.reverse()
        } else {
            primary
        };
        primary
            .then_with(|| a.filename.cmp(&b.filename))
            .then_with(|| path_key(&a.folder).cmp(&path_key(&b.folder)))
    });
}

/// The rows of `asset_list` of the assets with these identifiers that exist and are not in the
/// trash, as `principal` sees them, without the capability `assets.view`: the admin's summaries
/// of the assets a form references (`ref_summaries`).
///
/// # Errors
///
/// The storage errors of the reads.
pub(crate) async fn summaries(
    runtime: &crate::action::Runtime,
    principal: &crate::action::Principal,
    ids: &[AssetId],
) -> Result<Vec<AssetView>, Error> {
    let mut exec = runtime.reader.exec();
    let mut found = Vec::new();
    for chunk in ids.chunks(rows::IDS_PER_STATEMENT) {
        found.extend(
            rows::by_ids(&exec, chunk)
                .await?
                .into_iter()
                .filter(|row| row.trashed_at.is_none()),
        );
    }
    let viewer = Viewer::of(&runtime.access, principal, &runtime.sites).await?;
    view::views(&mut exec, &viewer, found).await
}
