//! The screen loaders: one function per screen builds the props the screen needs, as the session's
//! principal, from read operations and public functions of the owning modules. The document
//! handler and the screens endpoint call the same loader, so statuses, permission checks and faults
//! are the same on a full load and on an in-app navigation.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::faults::{self, Failure};
use super::screens::Screen;
use crate::action::{Error, ErrorData, ErrorKind, Principal, ReadRegistry, Runtime};
use crate::auth::{AccessSummary, CurrentUser, LeafAction, RecentLeaf, UiStateSet};
use crate::id::LeafId;
use crate::schema::{PanelKind, ParentKind};

/// What a loader answers.
#[derive(Debug)]
pub(crate) enum Loaded {
    /// The view and its props.
    View {
        view: String,
        props: Map<String, Value>,
    },
    /// Where the client goes instead.
    Redirect { to: String, replace: bool },
}

/// What a loader runs with.
pub(crate) struct LoadCx {
    pub(crate) principal: Principal,
    pub(crate) current: CurrentUser,
    pub(crate) reads: Arc<ReadRegistry>,
    pub(crate) runtime: Arc<Runtime>,
    /// The registered extensions' namespaces and their resources' names.
    pub(crate) resources: Vec<(&'static str, Vec<&'static str>)>,
    /// The principal's access summary, computed once per load when a step first needs it.
    pub(crate) summary: tokio::sync::OnceCell<AccessSummary>,
}

/// The parameters of one load.
pub(crate) struct Request<'a> {
    pub(crate) screen: &'static Screen,
    pub(crate) params: &'a BTreeMap<String, String>,
    pub(crate) query: &'a BTreeMap<String, String>,
    /// Only these props; all without it.
    pub(crate) only: Option<&'a [String]>,
}

impl Request<'_> {
    fn wants(&self, prop: &str) -> bool {
        self.only
            .is_none_or(|only| only.iter().any(|name| name == prop))
    }

    fn param(&self, name: &str) -> &str {
        self.params.get(name).map_or("", String::as_str)
    }

    fn query(&self, name: &str) -> Option<&str> {
        self.query
            .get(name)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }
}

/// Runs the screen's loader: first its fault, then the loader. A loader runs inside the session
/// context of the request. A partial reload (`only`) records no use: the full load of the screen
/// did.
pub(crate) async fn load(cx: &LoadCx, request: &Request<'_>) -> Result<Loaded, Failure> {
    if let Some(target) = request.screen.fault {
        faults::apply(target).await?;
    }
    let loaded = run(cx, request).await?;
    if request.only.is_none() {
        record_use(cx, request, &loaded).await;
    }
    Ok(loaded)
}

/// The image the focal point editor of the asset detail shows: the original fitted inside
/// [`DETAIL_PREVIEW`] through a signed ad-hoc URL (generated on its first request), never the
/// original file of a transformable image; a plain image's original; `None` for any other asset.
async fn detail_preview(cx: &LoadCx, asset: &str) -> Result<Option<String>, Error> {
    let Ok(id) = asset.parse() else {
        return Ok(None);
    };
    let (width, height) = DETAIL_PREVIEW;
    let spec = crate::asset::AdHoc::size(width, height).fit(crate::asset::Fit::Contain);
    crate::asset::adhoc_url_of(&cx.runtime, id, &spec).await
}

/// The box of the asset detail's image: twice the 800 x 400 CSS pixels that hold the focal point
/// editor's image (at most 384 pixels high), so it stays sharp at density 2.
const DETAIL_PREVIEW: (u32, u32) = (1600, 800);

async fn run(cx: &LoadCx, request: &Request<'_>) -> Result<Loaded, Error> {
    match request.screen.name {
        "auth.login" | "auth.forgot" | "auth.reset" | "auth.invitation" | "account" => {
            Ok(view(request.screen.name, Map::new()))
        }
        "home" => home(cx).await,
        "site.home" => site_home(cx, request.param("site")).await,
        "panel" => panel(cx, request).await,
        "leaf.create" => leaf_create(cx, request).await,
        "leaf.edit" => leaf_edit(cx, request).await,
        "leaf.revisions" => leaf_revisions(cx, request).await,
        "redirects" => {
            let mut input = json!({ "site": request.param("site") });
            copy(&mut input, request, &[("q", "q"), ("origin", "origin")]);
            page(&mut input, request);
            resource_index(cx, request, "redirects", "redirect_list", input).await
        }
        "assets" => assets(cx, request).await,
        "asset.detail" => {
            let asset = request.param("assetId");
            let mut props = Map::new();
            if request.wants("asset") {
                props.insert(
                    "asset".into(),
                    not_found_on_bad_id(cx.read("asset_get", json!({ "asset": asset })).await)?,
                );
                // Only with the asset, whose read checked that the principal may view it.
                if request.wants("preview") {
                    props.insert("preview".into(), json!(detail_preview(cx, asset).await?));
                }
            }
            if request.wants("usages") {
                props.insert(
                    "usages".into(),
                    not_found_on_bad_id(cx.read("asset_usages", json!({ "asset": asset })).await)?,
                );
            }
            Ok(view("asset.detail", props))
        }
        "trash" => {
            let mut input = json!({});
            copy(
                &mut input,
                request,
                &[("kind", "kind"), ("group", "site_group"), ("q", "q")],
            );
            page(&mut input, request);
            resource_index(cx, request, "trash", "trash_list", input).await
        }
        "users" => {
            let mut input = json!({});
            copy(&mut input, request, &[("q", "q")]);
            page(&mut input, request);
            resource_index(cx, request, "users", "user_list", input).await
        }
        "user.invite" => {
            let roles = cx.read("role_list", json!({})).await?;
            Ok(resource_view(
                "resource.form",
                "users",
                json!({ "options": { "roles": roles } }),
            ))
        }
        "user.detail" => {
            let user = request.param("userId");
            let record = not_found_on_bad_id(cx.read("user_get", json!({ "user": user })).await)?;
            let roles = cx.read("role_list", json!({})).await?;
            let mut data = json!({ "record": record, "options": { "roles": roles } });
            if request.query("tab") == Some("tokens") {
                data["related"] =
                    json!({ "tokens": cx.read("token_list", json!({ "user": user })).await? });
            }
            Ok(resource_view("resource.detail", "users", data))
        }
        "roles" => resource_index(cx, request, "roles", "role_list", json!({})).await,
        "role.detail" => {
            let record = cx
                .read("role_get", json!({ "role": request.param("roleHandle") }))
                .await?;
            Ok(resource_view(
                "resource.detail",
                "roles",
                json!({ "record": record }),
            ))
        }
        "audit" => {
            let mut input = json!({});
            copy(
                &mut input,
                request,
                &[
                    ("actor", "actor"),
                    ("actor_type", "actor_type"),
                    ("action", "action"),
                    ("site", "site"),
                    ("leaf", "leaf"),
                    ("from", "from"),
                    ("to", "to"),
                ],
            );
            page(&mut input, request);
            resource_index(cx, request, "audit", "audit_list", input).await
        }
        "account.tokens" => {
            let input = json!({ "user": cx.current.user.to_string() });
            resource_index(cx, request, "tokens", "token_list", input).await
        }
        "resource.index" | "resource.create" | "resource.detail" => extension_resource(cx, request),
        _ => Err(not_found("screen", request.screen.name)),
    }
}

impl LoadCx {
    /// Runs a read operation as the principal.
    async fn read(&self, name: &str, input: Value) -> Result<Value, Error> {
        self.reads.run_json(&self.principal, name, input).await
    }

    /// The principal's access summary, computed by the first step of the load that asks.
    async fn summary(&self) -> &AccessSummary {
        self.summary
            .get_or_init(|| self.runtime.access.summary(&self.principal))
            .await
    }
}

fn view(name: &str, props: Map<String, Value>) -> Loaded {
    Loaded::View {
        view: name.to_owned(),
        props,
    }
}

/// The props of a resource screen: `{ resource, data }`.
fn resource_view(view_name: &str, resource: &str, data: Value) -> Loaded {
    let mut props = Map::new();
    props.insert("resource".into(), json!(resource));
    props.insert("data".into(), data);
    view(view_name, props)
}

/// The index view of a core resource: its rows from one read.
async fn resource_index(
    cx: &LoadCx,
    request: &Request<'_>,
    resource: &str,
    read: &str,
    input: Value,
) -> Result<Loaded, Error> {
    let mut data = Map::new();
    if request.wants("data") {
        data.insert("rows".into(), cx.read(read, input).await?);
    }
    Ok(resource_view(
        "resource.index",
        resource,
        Value::Object(data),
    ))
}

/// Copies query parameters into a read's input under their input names.
fn copy(input: &mut Value, request: &Request<'_>, names: &[(&str, &str)]) {
    for (from, to) in names {
        if let Some(value) = request.query(from) {
            input[*to] = json!(value);
        }
    }
}

/// The query's `page` as a number in the read's input; a page that is not a number is passed on
/// as text, so the read refuses it.
fn page(input: &mut Value, request: &Request<'_>) {
    if let Some(page) = request.query("page") {
        input["page"] = page
            .parse::<u64>()
            .map_or_else(|_| json!(page), |page| json!(page));
    }
}

/// An `invalid_input` of a read on the key of the screen's path (a malformed identifier) is the
/// not-found screen.
fn not_found_on_bad_id(result: Result<Value, Error>) -> Result<Value, Error> {
    result.map_err(|error| {
        if error.kind == ErrorKind::InvalidInput {
            not_found("record", "")
        } else {
            error
        }
    })
}

fn not_found(resource: &str, id: &str) -> Error {
    Error::not_found(resource, id.to_owned())
}

fn denied(message: impl Into<String>, site: Option<&str>) -> Error {
    Error::new(
        ErrorKind::PermissionDenied,
        message,
        ErrorData::PermissionDenied {
            permission: None,
            site: site.map(str::to_owned),
            reason: None,
        },
    )
}

/// `/admin`: the first viewable panel of the last used site, else of the first site the user may
/// access, in one step.
async fn home(cx: &LoadCx) -> Result<Loaded, Error> {
    let summary = cx.summary().await;
    let session = cx.read("session_get", json!({})).await?;
    let last = session["ui_state"]["last_site"].as_str();
    let site = summary
        .sites
        .iter()
        .filter(|site| !site.panels.is_empty())
        .find(|site| Some(site.site.as_str()) == last)
        .or_else(|| summary.sites.iter().find(|site| !site.panels.is_empty()))
        .ok_or_else(|| denied("The user may access no site.", None))?;
    let panel = &site.panels[0].panel;
    let to = panel_target(cx, &site.site, panel).await?;
    Ok(Loaded::Redirect { to, replace: false })
}

/// `/admin/sites/{site}`: the first panel of the site the user may view.
async fn site_home(cx: &LoadCx, site: &str) -> Result<Loaded, Error> {
    if cx.runtime.sites.site(site).is_none() {
        return Err(not_found("site", site));
    }
    let summary = cx.summary().await;
    let panel = summary
        .sites
        .iter()
        .find(|entry| entry.site == site)
        .and_then(|entry| entry.panels.first())
        .ok_or_else(|| {
            denied(
                format!("The user may not view the site {site}."),
                Some(site),
            )
        })?;
    let to = panel_target(cx, site, &panel.panel).await?;
    Ok(Loaded::Redirect { to, replace: false })
}

/// The URL a panel opens: the panel itself, or the edit screen of a single panel's leaf.
async fn panel_target(cx: &LoadCx, site: &str, panel: &str) -> Result<String, Error> {
    match single_leaf(cx, site, panel).await? {
        Some(leaf) => Ok(format!("/admin/sites/{site}/leaves/{leaf}")),
        None => Ok(format!("/admin/sites/{site}/panels/{panel}")),
    }
}

/// The leaf of a single panel; `None` for a panel of another kind.
async fn single_leaf(cx: &LoadCx, site: &str, panel: &str) -> Result<Option<LeafId>, Error> {
    let group = cx
        .runtime
        .sites
        .group_of(site)
        .ok_or_else(|| not_found("site", site))?
        .handle()
        .to_owned();
    let Some(def) = cx
        .runtime
        .schema
        .panels(&group)
        .iter()
        .find(|def| def.handle == panel)
    else {
        return Err(not_found("panel", panel));
    };
    if def.kind != PanelKind::Single {
        return Ok(None);
    }
    let Some(path) = def.leaf.as_deref() else {
        return Err(not_found("panel", panel));
    };
    let paths = crate::site::panel_paths::load(&mut cx.runtime.reader.exec(), &group).await?;
    use crate::schema::PanelPaths as _;
    paths
        .leaf_at(&group, path)
        .map(Some)
        .ok_or_else(|| not_found("panel", panel))
}

/// `/admin/sites/{site}/panels/{panel}` by the panel's kind.
async fn panel(cx: &LoadCx, request: &Request<'_>) -> Result<Loaded, Error> {
    let site = request.param("site");
    let handle = request.param("panel");
    let group = cx
        .runtime
        .sites
        .group_of(site)
        .ok_or_else(|| not_found("site", site))?
        .handle()
        .to_owned();
    let Some(def) = cx
        .runtime
        .schema
        .panels(&group)
        .iter()
        .find(|def| def.handle == handle)
    else {
        return Err(not_found("panel", handle));
    };
    let summary = cx.summary().await;
    let viewable = summary
        .sites
        .iter()
        .find(|entry| entry.site == site)
        .is_some_and(|entry| entry.panels.iter().any(|panel| panel.panel == handle));
    if !viewable {
        return Err(denied(
            format!("The user may not view the panel {handle} on {site}."),
            Some(site),
        ));
    }
    match def.kind {
        PanelKind::Single => {
            let to = panel_target(cx, site, handle).await?;
            Ok(Loaded::Redirect { to, replace: true })
        }
        PanelKind::Tree => {
            let mut props = Map::new();
            if request.wants("root") {
                props.insert("root".into(), tree_root(cx, request, site, handle).await?);
            }
            Ok(view("panel.tree", props))
        }
        PanelKind::List => {
            let mut props = Map::new();
            if request.wants("parent") {
                // Where "Add {content type}" creates the new leaf: the leaf at the panel's path,
                // the data root for a panel on `/_data`, or nowhere when the path names no leaf.
                let parent = match def.from.as_deref() {
                    Some("/_data") => json!({ "root": "data" }),
                    Some(path) => {
                        let paths =
                            crate::site::panel_paths::load(&mut cx.runtime.reader.exec(), &group)
                                .await?;
                        use crate::schema::PanelPaths as _;
                        paths
                            .leaf_at(&group, path)
                            .map_or(Value::Null, |leaf| json!({ "leaf": leaf.to_string() }))
                    }
                    None => Value::Null,
                };
                props.insert("parent".into(), parent);
            }
            if request.wants("rows") {
                let mut input = json!({ "site": site, "panel": handle });
                copy(
                    &mut input,
                    request,
                    &[("q", "q"), ("status", "status"), ("sort", "sort")],
                );
                page(&mut input, request);
                let filters: Map<String, Value> = request
                    .query
                    .iter()
                    .filter(|(name, value)| {
                        !value.is_empty() && !request.screen.query.contains(&name.as_str())
                    })
                    .map(|(name, value)| (name.clone(), json!(value)))
                    .collect();
                if !filters.is_empty() {
                    input["filters"] = Value::Object(filters);
                }
                props.insert("rows".into(), cx.read("leaf_list", input).await?);
            }
            if request.wants("filter_options") {
                let mut options = Map::new();
                for field in def.filter_fields(&cx.runtime.schema) {
                    if let crate::schema::FieldKind::Relation { to, .. } = &field.kind {
                        let input = json!({
                            "site": site,
                            "content_types": to,
                            "scope": "picker",
                            "sort": "title",
                            "per_page": 200,
                        });
                        options.insert(field.handle.clone(), cx.read("leaf_search", input).await?);
                    }
                }
                props.insert("filter_options".into(), Value::Object(options));
            }
            Ok(view("panel.list", props))
        }
    }
}

/// The `root` of a tree panel: its root item and the root's children, or with `q` the panel's
/// matches with their ancestors in place of the children.
async fn tree_root(
    cx: &LoadCx,
    request: &Request<'_>,
    site: &str,
    panel: &str,
) -> Result<Value, Error> {
    let top = cx
        .read("tree_list", json!({ "site": site, "panel": panel }))
        .await?;
    let item = top["items"].get(0).cloned().unwrap_or(Value::Null);
    let children = match (request.query("q"), item["leaf"].as_str()) {
        (Some(q), _) => {
            cx.read("tree_list", json!({ "site": site, "panel": panel, "q": q }))
                .await?
        }
        (None, Some(root)) => {
            cx.read(
                "tree_list",
                json!({ "site": site, "panel": panel, "parent": root }),
            )
            .await?
        }
        (None, None) => Value::Null,
    };
    Ok(json!({ "item": item, "children": children }))
}

/// `/admin/sites/{site}/leaves/new?type=&parent=`.
async fn leaf_create(cx: &LoadCx, request: &Request<'_>) -> Result<Loaded, Error> {
    let site = request.param("site");
    if cx.runtime.sites.site(site).is_none() {
        return Err(not_found("site", site));
    }
    let content_type = request.query("type").unwrap_or_default();
    let not_here = || {
        Error::not_allowed_here(
            "child_type_not_allowed",
            json!({}),
            format!("A {content_type} leaf cannot be created here."),
        )
    };
    let Some(def) = cx.runtime.schema.content_type(content_type) else {
        return Err(not_here());
    };
    // The parent as storage holds it, without a view check: whether the principal may create the
    // leaf there is `Access::leaf_at`'s to decide, also for a parent no panel of theirs includes,
    // such as the leaf at a list panel's path for an editor limited to that panel.
    let parent = match request.query("parent") {
        Some(parent) => {
            let Ok(id) = parent.parse::<LeafId>() else {
                return Err(not_here());
            };
            let in_group = |group: &str| {
                cx.runtime
                    .sites
                    .group_of(site)
                    .is_some_and(|of| of.handle() == group)
            };
            let place = match crate::storage::place(&mut cx.runtime.reader.exec(), id).await? {
                Some(place)
                    if place.trashed_in.is_none()
                        && in_group(&place.site_group)
                        && place.document_sites().any(|on| on == site) =>
                {
                    place
                }
                _ => return Err(not_here()),
            };
            let mixed = cx
                .runtime
                .schema
                .content_type(&place.content_type)
                .is_some_and(|parent_def| parent_def.routable != def.routable);
            if mixed
                || !cx
                    .runtime
                    .schema
                    .allows_child(ParentKind::Leaf(&place.content_type), content_type)
            {
                return Err(not_here());
            }
            Some(id)
        }
        None => None,
    };
    cx.runtime
        .access
        .leaf_at(&cx.principal, LeafAction::Edit, parent, content_type, site)
        .await?;
    let mut props = Map::new();
    props.insert("content_type".into(), json!(content_type));
    let parent_summary = match parent {
        Some(id) => {
            let refs = super::refs::summarize(
                &cx.runtime,
                &cx.principal,
                cx.summary().await,
                &super::refs::RefSummaries {
                    site: site.to_owned(),
                    leaves: vec![id.to_string()],
                    assets: Vec::new(),
                },
            )
            .await?;
            refs["leaves"][id.to_string()].clone()
        }
        None => Value::Null,
    };
    props.insert("parent".into(), parent_summary);
    let unplaced = || json!({ "panel": null, "ancestors": [] });
    let breadcrumb = match parent {
        Some(id) => {
            let crumbs = breadcrumb(cx, id, site, &Value::Null).await?;
            // Only a panel the principal may view on the site names the way there.
            let summary = cx.summary().await;
            let viewable = crumbs["panel"].as_str().is_some_and(|panel| {
                summary.sites.iter().any(|entry| {
                    entry.site == site && entry.panels.iter().any(|held| held.panel == panel)
                })
            });
            if viewable { crumbs } else { unplaced() }
        }
        None => unplaced(),
    };
    props.insert("breadcrumb".into(), breadcrumb);
    Ok(view("leaf.create", props))
}

/// The leaf of a leaf screen's path; a malformed identifier is the not-found screen.
fn leaf_id(request: &Request<'_>) -> Result<LeafId, Error> {
    request
        .param("leafId")
        .parse::<LeafId>()
        .map_err(|_| not_found("leaf", request.param("leafId")))
}

/// `/admin/sites/{site}/leaves/{leafId}`.
async fn leaf_edit(cx: &LoadCx, request: &Request<'_>) -> Result<Loaded, Error> {
    let site = request.param("site");
    let leaf = leaf_id(request)?;
    let doc = cx
        .read(
            "leaf_get",
            json!({ "leaf": leaf.to_string(), "site": site }),
        )
        .await?;
    let mut props = Map::new();
    if request.wants("leaf") {
        props.insert("leaf".into(), doc.clone());
    }
    if request.wants("access") {
        props.insert("access".into(), access(cx, leaf, site).await?);
    }
    if request.wants("breadcrumb") {
        props.insert("breadcrumb".into(), breadcrumb(cx, leaf, site, &doc).await?);
    }
    if request.wants("refs") {
        props.insert("refs".into(), refs_of(cx, site, &doc).await?);
    }
    if request.wants("revision_count") {
        let revisions = cx
            .read(
                "revision_list",
                json!({ "leaf": leaf.to_string(), "site": site }),
            )
            .await?;
        props.insert("revision_count".into(), json!(count_items(&revisions)));
    }
    Ok(view("leaf.edit", props))
}

/// The number of entries of a list read's output: its `items`, or the array itself.
fn count_items(output: &Value) -> usize {
    output
        .get("items")
        .and_then(Value::as_array)
        .or_else(|| output.as_array())
        .map_or(0, Vec::len)
}

/// For every site of the leaf's group the user may view: the leaf actions the principal holds on
/// this leaf there.
async fn access(cx: &LoadCx, leaf: LeafId, site: &str) -> Result<Value, Error> {
    let group = cx
        .runtime
        .sites
        .group_of(site)
        .map(|group| group.handle().to_owned())
        .unwrap_or_default();
    let sites: Vec<&str> = cx
        .summary()
        .await
        .sites
        .iter()
        .filter(|entry| entry.site_group == group)
        .map(|entry| entry.site.as_str())
        .collect();
    let held = cx
        .runtime
        .access
        .leaf_actions_on(&cx.principal, leaf, &sites)
        .await?;
    let mut out = Map::new();
    for (site, actions) in sites.into_iter().zip(held) {
        out.insert(site.to_owned(), json!(actions));
    }
    Ok(Value::Object(out))
}

/// The breadcrumb of a leaf: the panel it belongs to (the first that includes it), and for a tree
/// panel each ancestor from the panel's root down, with its title on the site.
async fn breadcrumb(cx: &LoadCx, leaf: LeafId, site: &str, _doc: &Value) -> Result<Value, Error> {
    let mut exec = cx.runtime.reader.exec();
    let Some(place) = crate::storage::place(&mut exec, leaf).await? else {
        return Ok(json!({ "panel": null, "ancestors": [] }));
    };
    let paths = crate::site::panel_paths::load(&mut exec, &place.site_group).await?;
    let panels = cx
        .runtime
        .schema
        .panels_including(&place.site_group, &place.place(), &paths);
    let Some(def) = panels.first() else {
        return Ok(json!({ "panel": null, "ancestors": [] }));
    };
    let mut ancestors = Vec::new();
    if def.kind == PanelKind::Tree {
        use crate::schema::PanelPaths as _;
        let root = def
            .from
            .as_deref()
            .and_then(|path| paths.leaf_at(&place.site_group, path));
        let chain = cx.runtime.storage.ancestors(leaf, site).await?;
        let mut started = root.is_none();
        for ancestor in chain {
            if Some(ancestor.id) == root {
                started = true;
            }
            if started {
                ancestors.push(json!({ "leaf": ancestor.id, "title": ancestor.title }));
            }
        }
    }
    Ok(json!({ "panel": def.handle, "ancestors": ancestors }))
}

/// `ref_summaries` for every reference of a document's fields.
async fn refs_of(cx: &LoadCx, site: &str, doc: &Value) -> Result<Value, Error> {
    let (leaves, assets) = references(cx, doc);
    super::refs::summarize(
        &cx.runtime,
        &cx.principal,
        cx.summary().await,
        &super::refs::RefSummaries {
            site: site.to_owned(),
            leaves,
            assets,
        },
    )
    .await
}

/// The leaves and assets a document of `leaf_get` references, each once, in document order.
fn references(cx: &LoadCx, doc: &Value) -> (Vec<String>, Vec<String>) {
    let mut leaves: Vec<String> = Vec::new();
    let mut assets: Vec<String> = Vec::new();
    let content_type = doc["content_type"].as_str().unwrap_or_default();
    let Ok(fields) = serde_json::from_value::<crate::storage::Fields>(
        doc.get("fields").cloned().unwrap_or(Value::Null),
    ) else {
        return (leaves, assets);
    };
    if let Ok(found) = cx.runtime.schema.references(content_type, &fields) {
        for reference in found {
            match reference.target {
                crate::schema::RefTarget::Leaf(leaf) => {
                    let id = leaf.to_string();
                    if !leaves.contains(&id) {
                        leaves.push(id);
                    }
                }
                crate::schema::RefTarget::Asset(asset) => {
                    let id = asset.to_string();
                    if !assets.contains(&id) {
                        assets.push(id);
                    }
                }
            }
        }
    }
    (leaves, assets)
}

/// `/admin/sites/{site}/leaves/{leafId}/revisions[/{n}]?compare=`.
async fn leaf_revisions(cx: &LoadCx, request: &Request<'_>) -> Result<Loaded, Error> {
    let site = request.param("site");
    let leaf = leaf_id(request)?;
    let id = leaf.to_string();
    let doc = cx
        .read("leaf_get", json!({ "leaf": id, "site": site }))
        .await?;
    let revisions = cx
        .read("revision_list", json!({ "leaf": id, "site": site }))
        .await?;
    let revision = |number: u64| {
        let id = id.clone();
        async move {
            cx.read(
                "revision_get",
                json!({ "leaf": id, "site": site, "revision": number }),
            )
            .await
        }
    };
    let selected = request
        .params
        .get("n")
        .map(|n| n.parse::<u64>().map_err(|_| not_found("revision", n)))
        .transpose()?;
    let side = |compare: &str| -> Option<Side> {
        match compare {
            "live" => Some(Side::Live),
            "draft" => Some(Side::Draft),
            number => number.parse::<u64>().ok().map(Side::Revision),
        }
    };
    let published = doc.get("live").is_some_and(|live| !live.is_null());
    let (from, to) = match selected {
        Some(number) => (
            request
                .query("compare")
                .and_then(side)
                .or_else(|| number.checked_sub(1).filter(|n| *n > 0).map(Side::Revision)),
            Some(Side::Revision(number)),
        ),
        None => (
            request.query("compare").and_then(side).or_else(|| {
                if published {
                    Some(Side::Live)
                } else {
                    let count = u64::try_from(count_items(&revisions)).unwrap_or(0);
                    count.checked_sub(1).filter(|n| *n > 0).map(Side::Revision)
                }
            }),
            Some(Side::Draft),
        ),
    };
    let mut documents = Vec::new();
    for side in [from, to] {
        documents.push(match side {
            None => Value::Null,
            Some(Side::Draft) => doc.clone(),
            Some(Side::Live) => cx
                .read(
                    "leaf_get",
                    json!({ "leaf": id, "site": site, "variant": "live" }),
                )
                .await
                .unwrap_or(Value::Null),
            Some(Side::Revision(number)) => revision(number).await?,
        });
    }
    let mut props = Map::new();
    let to_doc = documents.pop().unwrap_or(Value::Null);
    let from_doc = documents.pop().unwrap_or(Value::Null);
    if request.wants("refs") {
        let (mut leaves, mut assets) = references(cx, &from_doc);
        let (more_leaves, more_assets) = references(cx, &to_doc);
        leaves.extend(
            more_leaves
                .into_iter()
                .filter(|id| !leaves.contains(id))
                .collect::<Vec<_>>(),
        );
        assets.extend(
            more_assets
                .into_iter()
                .filter(|id| !assets.contains(id))
                .collect::<Vec<_>>(),
        );
        props.insert(
            "refs".into(),
            super::refs::summarize(
                &cx.runtime,
                &cx.principal,
                cx.summary().await,
                &super::refs::RefSummaries {
                    site: site.to_owned(),
                    leaves,
                    assets,
                },
            )
            .await?,
        );
    }
    if request.wants("leaf") {
        props.insert("leaf".into(), doc);
    }
    if request.wants("revisions") {
        props.insert("revisions".into(), revisions);
    }
    if request.wants("from") {
        props.insert("from".into(), from_doc);
    }
    if request.wants("to") {
        props.insert("to".into(), to_doc);
    }
    if request.wants("access") {
        props.insert("access".into(), access(cx, leaf, site).await?);
    }
    Ok(view("leaf.revisions", props))
}

/// A side of the revision compare view.
#[derive(Clone, Copy)]
enum Side {
    Live,
    Draft,
    Revision(u64),
}

/// `/admin/assets`.
async fn assets(cx: &LoadCx, request: &Request<'_>) -> Result<Loaded, Error> {
    let mut props = Map::new();
    if request.wants("folders") {
        props.insert("folders".into(), cx.read("folder_list", json!({})).await?);
    }
    if request.wants("rows") {
        let mut input = json!({});
        copy(
            &mut input,
            request,
            &[
                ("folder", "folder"),
                ("q", "q"),
                ("type", "type"),
                ("missing_alt", "missing_alt"),
            ],
        );
        page(&mut input, request);
        props.insert("rows".into(), cx.read("asset_list", input).await?);
    }
    Ok(view("assets", props))
}

/// The screens of an extension's resources: the resource must be one the extension registers.
fn extension_resource(cx: &LoadCx, request: &Request<'_>) -> Result<Loaded, Error> {
    let namespace = request.param("namespace");
    let name = request.param("resource");
    let known = cx
        .resources
        .iter()
        .any(|(registered, resources)| *registered == namespace && resources.contains(&name));
    if !known {
        return Err(not_found("resource", &format!("{namespace}.{name}")));
    }
    let view_name = match request.screen.name {
        "resource.create" => "resource.form",
        "resource.detail" => "resource.detail",
        _ => "resource.index",
    };
    Ok(resource_view(
        view_name,
        &format!("{namespace}.{name}"),
        json!({}),
    ))
}

/// The side effects of a successful load: the last used site of a site-specific screen, and the
/// recently opened leaf of `leaf.edit`. They are no write actions, and a failure changes nothing
/// for the screen.
async fn record_use(cx: &LoadCx, request: &Request<'_>, loaded: &Loaded) {
    if !matches!(loaded, Loaded::View { .. }) {
        return;
    }
    let Some(site) = request.params.get("site") else {
        return;
    };
    let recent_leaf = (request.screen.name == "leaf.edit")
        .then(|| request.param("leafId").parse::<LeafId>().ok())
        .flatten()
        .map(|leaf| RecentLeaf {
            leaf,
            site: site.clone(),
        });
    let input = UiStateSet {
        last_site: Some(site.clone()),
        sidebar_collapsed: None,
        recent_leaf,
    };
    if let Err(error) = crate::auth::ui_state_set(&cx.current, input).await {
        tracing::warn!(target: "oxleaf", "the admin could not store the UI state: {error}");
    }
}
