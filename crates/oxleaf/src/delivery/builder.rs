//! `PropsBuilder`: the props of a page from its document, with references resolved one level deep,
//! asset data, layout leaves, site, alternates, ancestors, the SEO members and the extensions.
//!
//! The number of storage reads for one page does not depend on the number of blocks or references
//! in its document: one document read, one lookup per layout leaf, two batches of leaves, one batch
//! of assets, and one read each for the localizations and the ancestors.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Map, Value};

use super::BoxFuture;
use super::plan::{FieldPlan, PropsPlan, ResolvedRefs, map_fields, props_plan};
use super::props::{
    Alternate, AssetRef, LeafData, LeafMeta, LeafProps, LeafRef, NotFoundProps, OgImage, PropMap,
    PropValue, SeoProps, SiteProps,
};
use super::renderer::Delivery;
use crate::action::{Error, ErrorData, ErrorKind};
use crate::id::{AssetId, LeafId};
use crate::schema::{FieldType, Fields, RefTarget, SchemaDescription};
use crate::site::{Site, SiteRegistry};
use crate::storage::{LeafSummary, LocalizationState, Storage, StoredLeaf};

pub use crate::storage::Variant;

/// Data a props extension adds to the pages of a content type, under `data`.
pub trait PropsExtension: Send + Sync + 'static {
    /// The map merged into `props.data`.
    fn extend<'a>(
        &'a self,
        cx: &'a PropsContext<'a>,
        props: &'a LeafProps,
    ) -> BoxFuture<'a, Result<Map<String, Value>, Error>>;
}

/// A closure that returns its future boxed is an extension:
/// `.extend("page", |cx, props| Box::pin(async move { … }))`.
impl<F> PropsExtension for F
where
    F: for<'a> Fn(
            &'a PropsContext<'a>,
            &'a LeafProps,
        ) -> BoxFuture<'a, Result<Map<String, Value>, Error>>
        + Send
        + Sync
        + 'static,
{
    fn extend<'a>(
        &'a self,
        cx: &'a PropsContext<'a>,
        props: &'a LeafProps,
    ) -> BoxFuture<'a, Result<Map<String, Value>, Error>> {
        self(cx, props)
    }
}

/// What a props extension can read while it runs.
pub struct PropsContext<'a> {
    site: &'a Site,
    variant: Variant,
    builder: &'a PropsBuilder,
}

impl PropsContext<'_> {
    /// The site of the request.
    #[must_use]
    pub fn site(&self) -> &Site {
        self.site
    }

    /// `Live`, or `Draft` in preview.
    #[must_use]
    pub fn variant(&self) -> Variant {
        self.variant
    }

    /// The leaves with their fields, as references resolve; unresolvable ids are left out and the
    /// input order is kept.
    ///
    /// # Errors
    ///
    /// When storage fails.
    pub async fn leaf_refs(&self, ids: &[LeafId]) -> Result<Vec<LeafRef>, Error> {
        self.builder.leaf_refs(self.site, ids).await
    }

    /// The assets for the site; unresolvable ids are left out and the input order is kept.
    ///
    /// # Errors
    ///
    /// When storage fails.
    pub async fn asset_refs(&self, ids: &[AssetId]) -> Result<Vec<AssetRef>, Error> {
        self.builder.asset_refs(self.site, ids).await
    }
}

/// Builds leaf props. A container service: `Inject<PropsBuilder>`, or `TestApp::resolve`. Its
/// reads of asset data need the app: call it inside a request, a command, a job or
/// `Application::scope`.
pub struct PropsBuilder {
    storage: Arc<dyn Storage>,
    schema: Arc<SchemaDescription>,
    sites: Arc<SiteRegistry>,
    delivery: Arc<Delivery>,
    /// The plan of every content type.
    plans: HashMap<String, PropsPlan>,
    /// The plan of every content type as a first-level reference maps it: without its top-level
    /// blocks and rich text fields.
    ref_plans: HashMap<String, PropsPlan>,
}

impl std::fmt::Debug for PropsBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PropsBuilder").finish_non_exhaustive()
    }
}

#[laravel::container::singleton]
async fn props_builder(
    storage: Arc<dyn Storage>,
    schema: Arc<SchemaDescription>,
    sites: Arc<SiteRegistry>,
    delivery: Arc<Delivery>,
) -> laravel::Result<PropsBuilder> {
    Ok(PropsBuilder::new(storage, schema, sites, delivery))
}

/// What a page build reads beyond the page's own variant: in preview, the variant extensions see
/// and the leaf whose layout entry comes from its working draft.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageBuild {
    pub(crate) leaf: LeafId,
    pub(crate) variant: Variant,
    pub(crate) extension_variant: Variant,
    pub(crate) draft_layout_leaf: Option<LeafId>,
}

impl PropsBuilder {
    pub(crate) fn new(
        storage: Arc<dyn Storage>,
        schema: Arc<SchemaDescription>,
        sites: Arc<SiteRegistry>,
        delivery: Arc<Delivery>,
    ) -> PropsBuilder {
        let mut plans = HashMap::new();
        let mut ref_plans = HashMap::new();
        for def in schema.content_types() {
            let Some(plan) = props_plan(&schema, &def.handle) else {
                continue;
            };
            let mut trimmed = plan.clone();
            trimmed.root.retain(is_referenced_field);
            plans.insert(def.handle.clone(), plan);
            ref_plans.insert(def.handle.clone(), trimmed);
        }
        PropsBuilder {
            storage,
            schema,
            sites,
            delivery,
            plans,
            ref_plans,
        }
    }

    /// The props of a page. `None` when the leaf has no document of that variant on the site, is
    /// disabled there, or is in the trash.
    ///
    /// # Errors
    ///
    /// When storage fails, and what an extension returns.
    pub async fn page(
        &self,
        site: &Site,
        leaf: LeafId,
        variant: Variant,
    ) -> Result<Option<LeafProps>, Error> {
        self.build_page(
            site,
            PageBuild {
                leaf,
                variant,
                extension_variant: variant,
                draft_layout_leaf: (variant == Variant::Draft).then_some(leaf),
            },
        )
        .await
    }

    /// One leaf's data without the page members: for layout leaves and for extensions. `None` as
    /// for [`page`](Self::page).
    ///
    /// # Errors
    ///
    /// When storage fails.
    pub async fn leaf_data(
        &self,
        site: &Site,
        leaf: LeafId,
        variant: Variant,
    ) -> Result<Option<LeafData>, Error> {
        let Some(stored) = self.load(site, leaf, variant).await? else {
            return Ok(None);
        };
        let refs = self
            .resolve_documents(
                site,
                &[(&stored.summary.content_type, &stored.document.fields)],
            )
            .await?;
        Ok(Some(self.leaf_data_of(site, &stored, &refs)?))
    }

    /// The leaves with their fields, as references resolve on the site; unresolvable ids are left
    /// out and the input order is kept.
    ///
    /// # Errors
    ///
    /// When storage fails.
    pub async fn leaf_refs(&self, site: &Site, ids: &[LeafId]) -> Result<Vec<LeafRef>, Error> {
        let refs = self.resolve_ids(site, ids, &[]).await?;
        Ok(ids
            .iter()
            .filter_map(|id| refs.leaves.get(id).cloned())
            .collect())
    }

    /// The assets for the site; assets that do not exist or are in the trash are left out and the
    /// input order is kept.
    ///
    /// # Errors
    ///
    /// When storage fails.
    pub async fn asset_refs(&self, site: &Site, ids: &[AssetId]) -> Result<Vec<AssetRef>, Error> {
        let assets = crate::asset::resolve(ids, site).await?;
        Ok(ids
            .iter()
            .filter_map(|id| assets.get(id).cloned())
            .collect())
    }

    /// The props of the not-found page: the site and the live layout leaves.
    ///
    /// # Errors
    ///
    /// When storage fails.
    pub(crate) async fn not_found(&self, site: &Site) -> Result<NotFoundProps, Error> {
        let layouts = self.layout_documents(site, None).await?;
        let documents: Vec<(&str, &Fields)> = layouts
            .iter()
            .filter_map(|(_, stored)| stored.as_ref())
            .map(|stored| {
                (
                    stored.summary.content_type.as_str(),
                    &stored.document.fields,
                )
            })
            .collect();
        let refs = self.resolve_documents(site, &documents).await?;
        Ok(NotFoundProps {
            site: site_props(site),
            layout: self.layout(site, &layouts, &refs)?,
        })
    }

    /// The plan of a content type.
    pub(crate) fn plan(&self, content_type: &str) -> Option<&PropsPlan> {
        self.plans.get(content_type)
    }

    /// The props of a page as [`page`](Self::page) builds them, with the preview choices of
    /// `build`.
    pub(crate) async fn build_page(
        &self,
        site: &Site,
        build: PageBuild,
    ) -> Result<Option<LeafProps>, Error> {
        let Some(stored) = self.load(site, build.leaf, build.variant).await? else {
            return Ok(None);
        };
        self.build_loaded(site, stored, build).await.map(Some)
    }

    /// The live props of a page whose live document a path lookup already read: the site handler
    /// reads no document twice.
    pub(crate) async fn live_page(
        &self,
        site: &Site,
        stored: StoredLeaf,
    ) -> Result<LeafProps, Error> {
        let build = PageBuild {
            leaf: stored.summary.id,
            variant: Variant::Live,
            extension_variant: Variant::Live,
            draft_layout_leaf: None,
        };
        self.build_loaded(site, stored, build).await
    }

    /// The props of a page from its loaded document, with the preview choices of `build`.
    pub(crate) async fn build_loaded(
        &self,
        site: &Site,
        stored: StoredLeaf,
        build: PageBuild,
    ) -> Result<LeafProps, Error> {
        let content_type = stored.summary.content_type.clone();
        let layouts = self.layout_documents(site, build.draft_layout_leaf).await?;
        let mut documents: Vec<(&str, &Fields)> =
            vec![(content_type.as_str(), &stored.document.fields)];
        documents.extend(
            layouts
                .iter()
                .filter_map(|(_, stored)| stored.as_ref())
                .map(|stored| {
                    (
                        stored.summary.content_type.as_str(),
                        &stored.document.fields,
                    )
                }),
        );
        let refs = self.resolve_documents(site, &documents).await?;

        let data = self.leaf_data_of(site, &stored, &refs)?;
        let alternates = self.alternates(site, &stored.summary).await?;
        let ancestors = self.ancestors(site, build.leaf).await?;
        let seo = self.seo(site, &data);
        let mut props = LeafProps {
            leaf: data.leaf,
            fields: data.fields,
            site: site_props(site),
            alternates,
            ancestors,
            seo,
            layout: self.layout(site, &layouts, &refs)?,
            data: Map::new(),
            preview: None,
        };

        let cx = PropsContext {
            site,
            variant: build.extension_variant,
            builder: self,
        };
        let mut data = Map::new();
        for extension in self.delivery.extensions_of(&content_type) {
            data.extend(extension.extend(&cx, &props).await?);
        }
        props.data = data;
        Ok(props)
    }

    /// The document of a leaf on a site: the live version, or a working draft that is enabled and
    /// reachable there.
    pub(crate) async fn load(
        &self,
        site: &Site,
        leaf: LeafId,
        variant: Variant,
    ) -> Result<Option<StoredLeaf>, Error> {
        let stored = self.storage.load(leaf, site.handle(), variant).await?;
        Ok(stored.filter(|stored| {
            variant == Variant::Live
                || (stored.summary.state == LocalizationState::Enabled && stored.summary.reachable)
        }))
    }

    /// Every registered layout leaf with its document, by key: the leaf at its path in the live
    /// tree of the site, or `draft_leaf`'s working draft when that leaf has the path.
    async fn layout_documents(
        &self,
        site: &Site,
        draft_leaf: Option<LeafId>,
    ) -> Result<Vec<(String, Option<StoredLeaf>)>, Error> {
        let draft = match draft_leaf {
            Some(leaf) if !self.delivery.layout_leaves().is_empty() => {
                self.load(site, leaf, Variant::Draft).await?
            }
            _ => None,
        };
        let mut layouts = Vec::with_capacity(self.delivery.layout_leaves().len());
        for (key, path) in self.delivery.layout_leaves() {
            let in_draft = draft
                .as_ref()
                .filter(|stored| stored.summary.path.as_deref() == Some(path.as_str()));
            let stored = match in_draft {
                Some(stored) => Some(stored.clone()),
                None => {
                    self.storage
                        .resolve_path(site.handle(), path, Variant::Live)
                        .await?
                }
            };
            layouts.push((key.clone(), stored));
        }
        Ok(layouts)
    }

    fn layout(
        &self,
        site: &Site,
        layouts: &[(String, Option<StoredLeaf>)],
        refs: &ResolvedRefs,
    ) -> Result<BTreeMap<String, Option<LeafData>>, Error> {
        let mut layout = BTreeMap::new();
        for (key, stored) in layouts {
            let data = match stored {
                Some(stored) => Some(self.leaf_data_of(site, stored, refs)?),
                None => None,
            };
            layout.insert(key.clone(), data);
        }
        Ok(layout)
    }

    /// A leaf's meta and its fields, mapped fully with the first-level references.
    fn leaf_data_of(
        &self,
        site: &Site,
        stored: &StoredLeaf,
        refs: &ResolvedRefs,
    ) -> Result<LeafData, Error> {
        let content_type = &stored.summary.content_type;
        let plan = self
            .plans
            .get(content_type)
            .ok_or_else(|| unknown_type(content_type))?;
        let read = self
            .schema
            .read(content_type, &stored.document.fields)
            .map_err(|_| unknown_type(content_type))?;
        let title = self.schema.title_of(content_type, &stored.document.fields);
        Ok(LeafData {
            leaf: self.meta(site, &stored.summary, title),
            fields: map_fields(plan, &read, refs),
        })
    }

    fn meta(&self, site: &Site, summary: &LeafSummary, title: String) -> LeafMeta {
        let routable = self.is_routable(&summary.content_type);
        let path = summary.path.clone().unwrap_or_default();
        LeafMeta {
            id: summary.id,
            content_type: summary.content_type.clone(),
            title,
            slug: summary.slug.clone().unwrap_or_default(),
            href: routable.then(|| site.url_path(&path)),
            url: routable.then(|| site.url(&path)),
            path,
            published_at: if summary.has_live {
                summary.published_at
            } else {
                None
            },
        }
    }

    fn is_routable(&self, content_type: &str) -> bool {
        self.schema
            .content_type(content_type)
            .is_some_and(|def| def.routable)
    }

    /// The first-level references of documents, each `(content type, stored fields)`.
    async fn resolve_documents(
        &self,
        site: &Site,
        documents: &[(&str, &Fields)],
    ) -> Result<ResolvedRefs, Error> {
        let mut leaves = Vec::new();
        let mut assets = Vec::new();
        for (content_type, fields) in documents {
            collect(
                &self.schema,
                content_type,
                fields,
                |_| true,
                &mut leaves,
                &mut assets,
            );
        }
        self.resolve_ids(site, &leaves, &assets).await
    }

    /// The first-level references of leaves and assets: the leaves that resolve with their fields
    /// (whose own relations carry no fields), every asset of the leaves and of `assets`.
    async fn resolve_ids(
        &self,
        site: &Site,
        leaf_ids: &[LeafId],
        asset_ids: &[AssetId],
    ) -> Result<ResolvedRefs, Error> {
        let first = self.published(site, leaf_ids).await?;

        let mut second_ids = Vec::new();
        let mut assets: Vec<AssetId> = asset_ids.to_vec();
        for leaf in first.values() {
            collect(
                &self.schema,
                &leaf.content_type,
                &leaf.fields,
                |handle| self.is_mapped_by_reference(&leaf.content_type, handle),
                &mut second_ids,
                &mut assets,
            );
        }
        second_ids.retain(|id| !first.contains_key(id));
        let second = self.published(site, &second_ids).await?;
        let assets = if assets.is_empty() {
            HashMap::new()
        } else {
            crate::asset::resolve(&assets, site).await?
        };

        let mut inner = ResolvedRefs {
            leaves: HashMap::new(),
            assets,
        };
        for leaf in first.values().chain(second.values()) {
            inner
                .leaves
                .insert(leaf.id, self.reference(site, leaf, None));
        }
        let mut refs = ResolvedRefs {
            leaves: HashMap::with_capacity(first.len()),
            assets: inner.assets.clone(),
        };
        for leaf in first.values() {
            let fields = match (
                self.ref_plans.get(&leaf.content_type),
                self.schema.read(&leaf.content_type, &leaf.fields),
            ) {
                (Some(plan), Ok(read)) => map_fields(plan, &read, &inner),
                _ => PropMap::default(),
            };
            refs.leaves
                .insert(leaf.id, self.reference(site, leaf, Some(fields)));
        }
        Ok(refs)
    }

    fn reference(&self, site: &Site, leaf: &Published, fields: Option<PropMap>) -> LeafRef {
        LeafRef {
            id: leaf.id,
            content_type: leaf.content_type.clone(),
            title: leaf.title.clone(),
            href: self
                .is_routable(&leaf.content_type)
                .then(|| site.url_path(&leaf.path)),
            fields,
        }
    }

    /// Whether a top-level field of a content type is in its first-level reference form.
    fn is_mapped_by_reference(&self, content_type: &str, handle: &str) -> bool {
        self.ref_plans
            .get(content_type)
            .is_some_and(|plan| plan.root.iter().any(|field| field.handle == handle))
    }

    /// The leaves that resolve on the site, by id, in one read.
    async fn published(
        &self,
        site: &Site,
        ids: &[LeafId],
    ) -> Result<HashMap<LeafId, Published>, Error> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut unique: Vec<LeafId> = Vec::with_capacity(ids.len());
        for id in ids {
            if !unique.contains(id) {
                unique.push(*id);
            }
        }
        let found = crate::query::leaves()
            .site(site)
            .ids(&unique)
            .get(&self.storage)
            .await?;
        Ok(found
            .into_iter()
            .map(|leaf| {
                (
                    leaf.id,
                    Published {
                        id: leaf.id,
                        content_type: leaf.content_type,
                        title: leaf.title,
                        path: leaf.path,
                        fields: leaf.fields,
                    },
                )
            })
            .collect())
    }

    /// One entry per site of the group, in group order, on which the leaf answers its path.
    async fn alternates(
        &self,
        site: &Site,
        summary: &LeafSummary,
    ) -> Result<Vec<Alternate>, Error> {
        if !self.is_routable(&summary.content_type) {
            return Ok(Vec::new());
        }
        let Some(group) = self.sites.group(site.site_group()) else {
            return Ok(Vec::new());
        };
        let localizations = self.storage.localizations(summary.id).await?;
        Ok(group
            .sites()
            .iter()
            .filter_map(|other| {
                let localization = localizations
                    .iter()
                    .find(|localization| localization.site == other.handle())?;
                if !answers(localization) {
                    return None;
                }
                let path = localization.path.as_deref()?;
                Some(Alternate {
                    site: other.handle().to_owned(),
                    name: other.name().to_owned(),
                    locale: other.locale().to_owned(),
                    url: other.url(path),
                    current: other.handle() == site.handle(),
                })
            })
            .collect())
    }

    /// The ancestors from the root down that resolve on the site, without fields.
    async fn ancestors(&self, site: &Site, leaf: LeafId) -> Result<Vec<LeafRef>, Error> {
        let ancestors = self.storage.ancestors(leaf, site.handle()).await?;
        Ok(ancestors
            .iter()
            .filter(|ancestor| answers(ancestor))
            .map(|ancestor| LeafRef {
                id: ancestor.id,
                content_type: ancestor.content_type.clone(),
                title: ancestor
                    .live_title
                    .clone()
                    .unwrap_or_else(|| ancestor.title.clone()),
                href: self
                    .is_routable(&ancestor.content_type)
                    .then(|| site.url_path(ancestor.path.as_deref().unwrap_or("/"))),
                fields: None,
            })
            .collect())
    }

    /// The SEO members of a page from its first `Seo` field, with the fallbacks.
    fn seo(&self, site: &Site, data: &LeafData) -> SeoProps {
        let seo = self
            .plans
            .get(&data.leaf.content_type)
            .and_then(|plan| plan.seo_field.as_deref())
            .and_then(|handle| match data.fields.get(handle) {
                Some(PropValue::Struct(fields)) => Some(fields),
                _ => None,
            });
        let text = |key: &str| {
            seo.and_then(|fields| match fields.get(key) {
                Some(PropValue::Plain(Value::String(text))) => {
                    Some(text.trim()).filter(|text| !text.is_empty())
                }
                _ => None,
            })
        };
        let no_index = seo.is_some_and(|fields| {
            matches!(
                fields.get("no_index"),
                Some(PropValue::Plain(Value::Bool(true)))
            )
        });
        let og_image = seo
            .and_then(|fields| match fields.get("og_image") {
                Some(PropValue::Asset(Some(asset))) => Some(asset),
                _ => None,
            })
            .filter(|asset| asset.kind == crate::asset::AssetKind::Image)
            .map(|asset| {
                let transform = self
                    .delivery
                    .og_transform()
                    .and_then(|handle| asset.transforms.get(handle));
                let (url, width, height) = match transform {
                    Some(transform) => (
                        transform.src.clone(),
                        Some(transform.width),
                        Some(transform.height),
                    ),
                    None => (asset.url.clone(), asset.width, asset.height),
                };
                let url = if url.starts_with('/') {
                    format!("{}{url}", site.origin())
                } else {
                    url
                };
                OgImage {
                    url,
                    width,
                    height,
                    alt: asset.alt.clone(),
                }
            });
        SeoProps {
            title: text("meta_title").map_or_else(|| data.leaf.title.clone(), str::to_owned),
            description: text("meta_description").map(str::to_owned),
            canonical: data.leaf.url.clone(),
            robots: no_index.then(|| "noindex".to_owned()),
            og_image,
        }
    }
}

/// A leaf as a published read returns it, with what its reference form needs.
struct Published {
    id: LeafId,
    content_type: String,
    title: String,
    path: String,
    fields: Fields,
}

/// Whether a localization answers its path: enabled, reachable, outside the trash, with a live
/// version.
fn answers(localization: &LeafSummary) -> bool {
    localization.state == LocalizationState::Enabled
        && localization.reachable
        && localization.has_live
        && localization.trashed_in.is_none()
        && localization.path.is_some()
}

/// A field a first-level reference keeps: every top-level field but blocks and rich text.
fn is_referenced_field(field: &FieldPlan) -> bool {
    !matches!(field.field_type, FieldType::Blocks | FieldType::RichText)
}

/// Adds the leaf and asset references of a stored document whose top-level field passes `keep`.
fn collect(
    schema: &SchemaDescription,
    content_type: &str,
    fields: &Fields,
    keep: impl Fn(&str) -> bool,
    leaves: &mut Vec<LeafId>,
    assets: &mut Vec<AssetId>,
) {
    let Ok(references) = schema.references(content_type, fields) else {
        return;
    };
    let mut seen_assets: HashSet<AssetId> = assets.iter().copied().collect();
    for reference in references {
        let top = reference.schema_path.split('.').next().unwrap_or_default();
        if !keep(top) {
            continue;
        }
        match reference.target {
            RefTarget::Leaf(id) => {
                if !leaves.contains(&id) {
                    leaves.push(id);
                }
            }
            RefTarget::Asset(id) => {
                if seen_assets.insert(id) {
                    assets.push(id);
                }
            }
        }
    }
}

fn site_props(site: &Site) -> SiteProps {
    SiteProps {
        handle: site.handle().to_owned(),
        name: site.name().to_owned(),
        locale: site.locale().to_owned(),
        group: site.site_group().to_owned(),
        url: site.url("/"),
    }
}

fn unknown_type(content_type: &str) -> Error {
    Error::new(
        ErrorKind::Internal,
        format!("the content type `{content_type}` of a stored leaf is not in the schema"),
        ErrorData::None,
    )
}
