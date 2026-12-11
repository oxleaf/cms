//! `ref_summaries`: what a form shows for the leaves and assets it references. An admin-only read,
//! served by R3 and composed of public reads of the owning modules; it is no MCP tool or command.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::action::{Error, ErrorData, ErrorKind, Principal, Runtime};
use crate::auth::AccessSummary;
use crate::editorial::Status;
use crate::id::{AssetId, LeafId};
use crate::schema::AssetKind;

/// The name of the read.
pub(crate) const NAME: &str = "ref_summaries";

/// At most this many identifiers together.
const MAX_IDS: usize = 200;

/// The most leaves one statement reads (the limit of a query's `ids`).
const IDS_PER_STATEMENT: usize = 1_000;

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
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct RefSummariesOutput {
    /// The summary of each leaf identifier, or `null`.
    pub(crate) leaves: BTreeMap<String, Option<LeafRefSummary>>,
    /// The summary of each asset identifier, or `null`.
    pub(crate) assets: BTreeMap<String, Option<AssetRefSummary>>,
}

/// What a form shows of a referenced leaf on a site: these members of the leaf's `leaf_search`
/// hit on the site, which a picker's hit has too.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct LeafRefSummary {
    /// The leaf's identifier.
    pub(crate) leaf: LeafId,
    /// The handle of the site the summary is about.
    pub(crate) site: String,
    /// The handle of the leaf's site group.
    pub(crate) site_group: String,
    /// The handle of the leaf's content type.
    pub(crate) content_type: String,
    /// The working draft's title on the site; without a document there, the title on the first
    /// site of the group where the leaf has one.
    pub(crate) title: String,
    /// The current slug; `null` without a document on the site.
    pub(crate) slug: Option<String>,
    /// The current path; `null` without a document on the site.
    pub(crate) path: Option<String>,
    /// The status of the leaf on the site.
    pub(crate) status: Status,
}

/// What a form shows of a referenced asset on a site: the file facts of the asset's `asset_list`
/// row, with its alt text and title on that site only, so every principal who may use the site
/// sees the same summary.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct AssetRefSummary {
    /// The asset's identifier (`id` of the row).
    pub(crate) asset: AssetId,
    /// The normalized filename, with its extension.
    pub(crate) filename: String,
    /// The folder path; `""` for the root.
    pub(crate) folder: String,
    /// The asset kind.
    pub(crate) kind: AssetKind,
    /// The media type of the file.
    pub(crate) media_type: String,
    /// Display pixels; `null` when unknown.
    pub(crate) width: Option<u32>,
    /// Display pixels; `null` when unknown.
    pub(crate) height: Option<u32>,
    /// The public URL of the original.
    pub(crate) url: String,
    /// The URL of the asset's thumbnail; `null` for a file that is no image.
    pub(crate) thumbnail_url: Option<String>,
    /// The alt text on the site; `null` when the row has no texts for the site.
    pub(crate) alt: Option<String>,
    /// The title on the site; `null` when the row has no texts for the site.
    pub(crate) title: Option<String>,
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
    let summary = runtime.access.summary(principal).await;
    summarize(runtime, principal, &summary, &input).await
}

/// The summaries of every identifier of `input`, without the limit of the read: the screen
/// loaders summarize every reference of a document, which may hold more than 200. `summary` is
/// the principal's access summary, which a loader computes once per load. The leaves and the
/// assets are read in a fixed number of statements, however many there are.
///
/// # Errors
///
/// `PermissionDenied` when the principal holds no leaf action on the site; the errors of the
/// reads it is composed of.
pub(crate) async fn summarize(
    runtime: &Runtime,
    principal: &Principal,
    summary: &AccessSummary,
    input: &RefSummaries,
) -> Result<Value, Error> {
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

    let found = leaf_summaries(runtime, &input.leaves, &input.site).await?;
    let leaves = input
        .leaves
        .iter()
        .map(|id| {
            let summary = id
                .parse::<LeafId>()
                .ok()
                .and_then(|leaf| found.get(&leaf))
                .map(|head| LeafRefSummary {
                    leaf: head.id,
                    site: head.site.clone(),
                    site_group: head.site_group.clone(),
                    content_type: head.content_type.clone(),
                    title: head.title.clone(),
                    slug: head.slug.clone(),
                    path: head.path.clone(),
                    status: head.status,
                });
            (id.clone(), summary)
        })
        .collect();

    let ids: Vec<AssetId> = input
        .assets
        .iter()
        .filter_map(|id| id.parse::<AssetId>().ok())
        .collect();
    let views = crate::asset::asset_summaries(runtime, principal, &ids).await?;
    let by_id: HashMap<AssetId, crate::asset::AssetView> =
        views.into_iter().map(|view| (view.id, view)).collect();
    // Read, not taken out: the input may name one asset more than once, also in another letter
    // case, and every entry gets its summary.
    let assets = input
        .assets
        .iter()
        .map(|id| {
            let summary = id
                .parse::<AssetId>()
                .ok()
                .and_then(|asset| by_id.get(&asset))
                .map(|view| asset_summary(view, &input.site));
            (id.clone(), summary)
        })
        .collect::<BTreeMap<String, Option<AssetRefSummary>>>();
    serde_json::to_value(RefSummariesOutput { leaves, assets }).map_err(|_| Error::internal())
}

/// The working-draft summaries on `site` of the leaves of `ids` that exist, are not in the trash
/// and belong to the site's group (placeholders included), by leaf.
async fn leaf_summaries(
    runtime: &Runtime,
    ids: &[String],
    site: &str,
) -> Result<HashMap<LeafId, crate::storage::LeafSummary>, Error> {
    let mut leaves: Vec<LeafId> = Vec::new();
    for leaf in ids.iter().filter_map(|id| id.parse::<LeafId>().ok()) {
        if !leaves.contains(&leaf) {
            leaves.push(leaf);
        }
    }
    let mut found = HashMap::new();
    for chunk in leaves.chunks(IDS_PER_STATEMENT) {
        let page = runtime
            .storage
            .find(&crate::editorial::summaries_of(site, chunk.to_vec()))
            .await?;
        found.extend(page.summaries.into_iter().map(|head| (head.id, head)));
    }
    Ok(found)
}

/// What a form shows of an asset on a site.
fn asset_summary(view: &crate::asset::AssetView, site: &str) -> AssetRefSummary {
    let text = |name: &str| {
        view.meta
            .get(site)
            .and_then(|meta| meta.get(name))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let (alt, title) = (text("alt"), text("title"));
    AssetRefSummary {
        asset: view.id,
        filename: view.filename.clone(),
        folder: view.folder.clone(),
        kind: view.kind,
        media_type: view.media_type.clone(),
        width: view.width,
        height: view.height,
        url: view.url.clone(),
        thumbnail_url: view.thumbnail_url.clone(),
        alt,
        title,
    }
}
