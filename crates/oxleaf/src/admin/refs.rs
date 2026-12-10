//! `ref_summaries`: what a form shows for the leaves and assets it references. An admin-only read,
//! served by R3 and composed of public reads of the owning modules; it is no MCP tool or command.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::action::{Error, ErrorData, ErrorKind, Principal, Runtime};
use crate::id::{AssetId, LeafId};

/// The name of the read.
pub(crate) const NAME: &str = "ref_summaries";

/// At most this many identifiers together.
const MAX_IDS: usize = 200;

/// The input of `ref_summaries`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RefSummaries {
    /// The site whose titles, paths and statuses the summaries show.
    pub(crate) site: String,
    /// The leaves, by identifier.
    #[serde(default)]
    pub(crate) leaves: Vec<String>,
    /// The assets, by identifier.
    #[serde(default)]
    pub(crate) assets: Vec<String>,
}

/// The output of `ref_summaries`: per identifier its summary, or `null` for one that is unknown,
/// purged, in the trash or of another site group.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct RefSummariesOutput {
    /// A hit of `leaf_search` per leaf identifier, or `null`.
    pub(crate) leaves: BTreeMap<String, Option<Value>>,
    /// A row of `asset_list` per asset identifier, or `null`.
    pub(crate) assets: BTreeMap<String, Option<Value>>,
}

/// Runs the read as `principal`.
///
/// # Errors
///
/// `InvalidInput` for an input that does not decode or holds more than 200 identifiers;
/// `PermissionDenied` when the principal holds no leaf action on the site; the errors of the
/// reads it is composed of.
pub(crate) async fn run(
    runtime: &Runtime,
    principal: &Principal,
    input: Value,
) -> Result<Value, Error> {
    let input: RefSummaries = serde_json::from_value(input).map_err(|error| {
        Error::invalid_input("", "type", format!("The input does not decode: {error}"))
    })?;
    if input.leaves.len() + input.assets.len() > MAX_IDS {
        return Err(Error::invalid_input(
            "",
            "max_items",
            "At most 200 identifiers can be summarized at once.",
        ));
    }
    summarize(runtime, principal, &input).await
}

/// The summaries of every identifier of `input`, without the limit of the read: the screen
/// loaders summarize every reference of a document, which may hold more than 200.
///
/// # Errors
///
/// `PermissionDenied` when the principal holds no leaf action on the site; the errors of the
/// reads it is composed of.
pub(crate) async fn summarize(
    runtime: &Runtime,
    principal: &Principal,
    input: &RefSummaries,
) -> Result<Value, Error> {
    let summary = runtime.access.summary(principal).await;
    let allowed = summary
        .sites
        .iter()
        .any(|site| site.site == input.site && !site.leaf_actions.is_empty());
    if !allowed {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            format!(
                "The principal holds no leaf action on the site {}.",
                input.site
            ),
            ErrorData::PermissionDenied {
                permission: None,
                site: Some(input.site.clone()),
                reason: None,
            },
        ));
    }

    let mut leaves = BTreeMap::new();
    for id in &input.leaves {
        let summary = match id.parse::<LeafId>() {
            Ok(leaf) => leaf_summary(runtime, leaf, &input.site).await?,
            Err(_) => None,
        };
        leaves.insert(id.clone(), summary);
    }

    let ids: Vec<AssetId> = input
        .assets
        .iter()
        .filter_map(|id| id.parse::<AssetId>().ok())
        .collect();
    let views = crate::asset::asset_summaries(runtime, principal, &ids).await?;
    let mut found: Map<String, Value> = Map::new();
    for view in views {
        let value = serde_json::to_value(&view).map_err(|_| Error::internal())?;
        found.insert(view.id.to_string(), asset_summary(&value, &input.site));
    }
    let mut assets = BTreeMap::new();
    for id in &input.assets {
        let key = id
            .parse::<AssetId>()
            .map(|asset| asset.to_string())
            .unwrap_or_default();
        assets.insert(id.clone(), found.get(&key).cloned());
    }
    Ok(json!(RefSummariesOutput { leaves, assets }))
}

/// What a form shows of an asset on a site: the row's file facts, and its alt text and title on
/// that site only, so every principal who may use the site sees the same summary.
fn asset_summary(row: &Value, site: &str) -> Value {
    let meta = &row["meta"][site];
    json!({
        "asset": row["id"],
        "filename": row["filename"],
        "folder": row["folder"],
        "kind": row["kind"],
        "media_type": row["media_type"],
        "width": row["width"],
        "height": row["height"],
        "url": row["url"],
        "thumbnail_url": row["thumbnail_url"],
        "alt": meta.get("alt").cloned().unwrap_or(Value::Null),
        "title": meta.get("title").cloned().unwrap_or(Value::Null),
    })
}

/// The summary of a leaf on a site, `None` when it is unknown, purged, in the trash or of another
/// group.
async fn leaf_summary(runtime: &Runtime, leaf: LeafId, site: &str) -> Result<Option<Value>, Error> {
    let place = crate::storage::place(&mut runtime.reader.exec(), leaf).await?;
    let Some(place) = place else {
        return Ok(None);
    };
    let same_group = runtime
        .sites
        .group_of(site)
        .is_some_and(|group| group.handle() == place.site_group);
    if place.trashed_in.is_some() || !same_group {
        return Ok(None);
    }
    let Some(head) = runtime.storage.head(leaf, site).await? else {
        return Ok(None);
    };
    Ok(Some(json!({
        "leaf": head.id,
        "site": head.site,
        "site_group": head.site_group,
        "content_type": head.content_type,
        "title": head.title,
        "slug": head.slug,
        "path": head.path,
        "status": head.status,
    })))
}
