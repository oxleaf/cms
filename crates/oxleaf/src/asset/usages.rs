//! `asset_usages`: where an asset is used, from the relation index.
//!
//! A usage is a reference to the asset from the working draft or the live version of a leaf that
//! is not in the trash, reported once per leaf and site with the field paths of all its references.
//! The module never scans documents; the relation index is the only source.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::rows;
use crate::action::{Error, Permission, Principal, Read, ReadCx, ReadMeta};
use crate::auth::{Access, Capability, LeafAction};
use crate::id::{AssetId, LeafId};
use crate::site::SiteRegistry;
use crate::storage::{LocalizationState, StorageRead, Usage, UsageQuery, UsageTarget};

/// The input of `asset_usages`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssetUsages {
    /// The asset.
    pub asset: AssetId,
}

/// What `asset_usages` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct AssetUsageList {
    /// Every leaf-and-site pair that uses the asset.
    pub total: u64,
    /// The pairs in leaves the reader may not view: `total` minus the number of `items`.
    pub hidden: u64,
    /// The pairs in leaves the reader may view: site groups in registration order, then the
    /// leaf's title, then its path, then the sites in group order.
    pub items: Vec<AssetUsage>,
}

/// One leaf on one site that refers to the asset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct AssetUsage {
    /// The leaf that refers to the asset.
    pub leaf: LeafId,
    /// The handle of the site.
    pub site: String,
    /// The handle of the site group the site belongs to.
    pub site_group: String,
    /// The handle of the leaf's content type.
    pub content_type: String,
    /// The leaf's title on the site: its working draft's.
    pub title: String,
    /// The field paths of the references, without duplicates, in ascending order.
    pub field_paths: Vec<String>,
    /// The schema paths of `field_paths` (block identifiers replaced by their block type
    /// handles, list item identifiers removed), without duplicates, in ascending order: what the
    /// admin labels the usage by without reading the document.
    pub schema_paths: Vec<String>,
    /// The working draft refers to the asset.
    pub in_draft: bool,
    /// The live version refers to the asset.
    pub in_live: bool,
}

/// `asset_usages`: needs `assets.view`.
impl Read for AssetUsages {
    type Output = AssetUsageList;
    const META: ReadMeta = ReadMeta {
        name: "asset_usages",
        struct_name: "AssetUsages",
        title: "List the usages of an asset",
        description: "Lists where an asset is referenced from working drafts and live versions: \
                      one row per leaf and site, with the field paths. total counts every usage, \
                      hidden those in leaves you may not view. Needs the capability assets.view.",
        needs: &[Permission::Capability(Capability::AssetsView)],
        user_only: false,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<AssetUsageList, Error> {
        let principal = cx.principal();
        cx.access()
            .capability(principal, Capability::AssetsView, None)
            .await?;
        let exec = cx.reader().exec();
        let in_library = rows::by_id(&exec, self.asset)
            .await?
            .is_some_and(|row| row.trashed_at.is_none());
        if !in_library {
            return Err(Error::not_found("asset", self.asset.to_string()));
        }
        list(cx.storage(), cx.access(), principal, cx.sites(), self.asset).await
    }
}

/// The usages of an asset in the library as `principal` sees them: what `asset_usages` returns.
/// `DeleteAsset` reads them inside its transaction for its `InUse` error.
///
/// # Errors
///
/// The storage errors of the reads.
pub(crate) async fn list(
    storage: &dyn StorageRead,
    access: &Access,
    principal: &Principal,
    sites: &SiteRegistry,
    asset: AssetId,
) -> Result<AssetUsageList, Error> {
    let usages = storage
        .usages(&UsageQuery {
            target: UsageTarget::Asset(asset),
            limit: None,
        })
        .await?;
    let pairs: Vec<(LeafId, &str)> = usages
        .items
        .iter()
        .map(|usage| (usage.source.id, usage.source.site.as_str()))
        .collect();
    let allowed = access
        .allowed_each(principal, LeafAction::View, &pairs)
        .await?;
    let visible: Vec<&Usage> = usages
        .items
        .iter()
        .zip(allowed)
        .filter_map(|(usage, allowed)| allowed.then_some(usage))
        .collect();

    // The order key of each leaf: its title and path on the first site of its group where it
    // has a working draft.
    let mut leaf_keys: HashMap<LeafId, (String, String)> = HashMap::new();
    for usage in &visible {
        let leaf = usage.source.id;
        if leaf_keys.contains_key(&leaf) {
            continue;
        }
        let localizations = storage.localizations(leaf).await?;
        let group_sites = sites
            .groups()
            .iter()
            .find(|group| group.handle() == usage.source.site_group.as_str())
            .map(|group| {
                group
                    .sites()
                    .iter()
                    .map(|site| site.handle().to_owned())
                    .collect::<Vec<String>>()
            })
            .unwrap_or_default();
        let first = group_sites.iter().find_map(|site| {
            localizations.iter().find(|localization| {
                &localization.site == site && localization.state != LocalizationState::Absent
            })
        });
        let key = first.map_or_else(
            || (String::new(), String::new()),
            |localization| {
                (
                    localization.title.to_lowercase(),
                    localization.path.clone().unwrap_or_default(),
                )
            },
        );
        leaf_keys.insert(leaf, key);
    }

    let groups = sites.groups();
    let position = |usage: &Usage| {
        let group = groups
            .iter()
            .position(|group| group.handle() == usage.source.site_group.as_str())
            .unwrap_or(usize::MAX);
        let site = groups
            .get(group)
            .and_then(|group| {
                group
                    .sites()
                    .iter()
                    .position(|site| site.handle() == usage.source.site.as_str())
            })
            .unwrap_or(usize::MAX);
        (group, site)
    };
    let mut ordered = visible;
    ordered.sort_by(|a, b| {
        let ((group_a, site_a), (group_b, site_b)) = (position(a), position(b));
        let key_a = leaf_keys.get(&a.source.id);
        let key_b = leaf_keys.get(&b.source.id);
        group_a
            .cmp(&group_b)
            .then_with(|| key_a.cmp(&key_b))
            .then_with(|| a.source.id.as_uuid().cmp(&b.source.id.as_uuid()))
            .then_with(|| site_a.cmp(&site_b))
    });

    let items: Vec<AssetUsage> = ordered.into_iter().map(item).collect();
    let shown = u64::try_from(items.len()).unwrap_or(u64::MAX);
    Ok(AssetUsageList {
        total: usages.total,
        hidden: usages.total.saturating_sub(shown),
        items,
    })
}

/// The item of one usage: its field paths and their schema paths, each without duplicates in
/// ascending order, and the variants that hold a reference.
fn item(usage: &Usage) -> AssetUsage {
    let mut field_paths: Vec<String> = usage
        .paths
        .iter()
        .map(|path| path.field_path.clone())
        .collect();
    field_paths.sort();
    field_paths.dedup();
    let mut schema_paths: Vec<String> = usage
        .paths
        .iter()
        .map(|path| path.schema_path.clone())
        .collect();
    schema_paths.sort();
    schema_paths.dedup();
    let source = &usage.source;
    AssetUsage {
        leaf: source.id,
        site: source.site.clone(),
        site_group: source.site_group.clone(),
        content_type: source.content_type.clone(),
        title: source.title.clone(),
        field_paths,
        schema_paths,
        in_draft: usage.paths.iter().any(|path| path.in_draft),
        in_live: usage.paths.iter().any(|path| path.in_live),
    }
}
