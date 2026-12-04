//! The schema `Lab` of docs/spec/storage.md "Test schemas", and its variants `LabV2` and
//! `LabSites4` for the rebuild ACs.
//!
//! Sites: the group `lab` with `lab-en` (`en`, no prefix), `lab-nl` (`nl`, `/nl`) and `lab-de`
//! (`de`, `/de`); the group `solo` with `solo-en` (`en`). The kit gives the sites its default
//! origins. Content types: `folder` (`Folder`), `item` (`Item`) and `datum` (`Datum`). No field
//! has a default other than `flag`. No role is needed, the ACs call storage directly, so `Lab`
//! has the default role `admin` (content-model.md 13) that every app needs to boot.
//!
//! The content `Lab/base` is written by [`write_base`] through the primitives of storage.md
//! sections 6 and 7; [`base_app`] gives an app that holds it.

use chrono::{DateTime, Utc};
use oxleaf::id::RevisionId;
use oxleaf::prelude::*;
use oxleaf::storage::{
    DocKind, Document, DraftWrite, NewLeaf, NewLocalization, NewRevision, ParentRef, PublishFrom,
    Stamp, StampActor, StampNames, StampSource, Tx,
};
use oxleaf::testing::{TestApp, fixture_id};
use serde_json::{Value, json};

/// Routable; children `folder` and `item`; title source `title`.
#[derive(ContentType)]
#[content_type(children(Folder, Item))]
pub struct Folder {
    pub title: String,
}

/// Routable; no children; title source `title`.
#[derive(ContentType)]
pub struct Item {
    pub title: String,
    #[indexed]
    pub code: String,
    #[indexed]
    pub rank: Option<f64>,
    #[indexed]
    pub flag: bool,
    #[indexed]
    pub seen_at: Option<chrono::DateTime<chrono::Utc>>,
    #[indexed]
    pub kind: Option<Kind>,
    #[indexed]
    pub tags: Vec<Tag>,
    #[indexed]
    pub mail: Option<Email>,
    #[indexed]
    pub body: RichText,
    pub note: String,
    pub owner: Option<Rel<Item>>,
    pub friends: Vec<Rel<Item>>,
    pub picture: Option<AssetId>,
    pub more: Option<Link>,
    pub meta: Meta,
    pub rows: List<Row>,
    pub blocks: Blocks<LabBlock>,
}

/// Not routable; no children; title source `name`.
#[derive(ContentType)]
#[content_type(non_routable)]
pub struct Datum {
    #[field(title)]
    pub name: String,
    #[indexed]
    pub value: String,
}

/// The select options of `item.kind`.
#[derive(Options, Debug)]
pub enum Kind {
    A,
    B,
    C,
}

/// The multi-select options of `item.tags`.
#[derive(Options, Debug)]
pub enum Tag {
    X,
    Y,
    Z,
}

/// The embedded struct `item.meta`.
#[derive(FieldGroup)]
pub struct Meta {
    #[indexed]
    pub score: Option<f64>,
    pub label: String,
}

/// The list item of `item.rows`.
#[derive(FieldGroup)]
pub struct Row {
    pub target: Option<Rel<Item>>,
    pub caption: String,
}

/// The block `card`.
#[derive(Block)]
pub struct Card {
    pub target: Option<Rel<Item>>,
    pub image: Option<AssetId>,
    pub text: RichText,
}

/// The blocks allowed in `item.blocks`: `card`.
#[derive(BlockSet)]
pub enum LabBlock {
    Card(Card),
}

/// `item` of `LabV2`: the field `note` is `#[indexed]`; everything else is `Item`'s.
#[derive(ContentType)]
#[content_type(handle = "item")]
pub struct ItemV2 {
    pub title: String,
    #[indexed]
    pub code: String,
    #[indexed]
    pub rank: Option<f64>,
    #[indexed]
    pub flag: bool,
    #[indexed]
    pub seen_at: Option<chrono::DateTime<chrono::Utc>>,
    #[indexed]
    pub kind: Option<Kind>,
    #[indexed]
    pub tags: Vec<Tag>,
    #[indexed]
    pub mail: Option<Email>,
    #[indexed]
    pub body: RichText,
    #[indexed]
    pub note: String,
    pub owner: Option<Rel<Item>>,
    pub friends: Vec<Rel<Item>>,
    pub picture: Option<AssetId>,
    pub more: Option<Link>,
    pub meta: Meta,
    pub rows: List<Row>,
    pub blocks: Blocks<LabBlock>,
}

/// The sites of `Lab`, and the default role `admin`; `with_fr` adds `lab-fr` after `lab-de`
/// (`LabSites4`).
fn sites(ox: &mut Oxleaf, with_fr: bool) {
    ox.site_group("lab", |group| {
        group.site("lab-en", |site| site.locale("en"));
        group.site("lab-nl", |site| site.locale("nl").prefix("/nl"));
        group.site("lab-de", |site| site.locale("de").prefix("/de"));
        if with_fr {
            group.site("lab-fr", |site| site.locale("fr").prefix("/fr"));
        }
    });
    ox.site_group("solo", |group| {
        group.site("solo-en", |site| site.locale("en"));
    });
    super::admin_role(ox);
}

/// The schema `Lab`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Folder>();
    ox.content_type::<Item>();
    ox.content_type::<Datum>();
    sites(ox, false);
}

/// The variant `LabV2`: `Lab` with `note` of `item` indexed.
pub fn configure_v2(ox: &mut Oxleaf) {
    ox.content_type::<Folder>();
    ox.content_type::<ItemV2>();
    ox.content_type::<Datum>();
    sites(ox, false);
}

/// The variant `LabSites4`: `Lab` with the fourth site `lab-fr` in the group `lab`.
pub fn configure_sites4(ox: &mut Oxleaf) {
    ox.content_type::<Folder>();
    ox.content_type::<Item>();
    ox.content_type::<Datum>();
    sites(ox, true);
}

/// The tables of docs/spec/storage.md section 3, as AC-STORE-07 lists them.
pub const TABLES: [&str; 13] = [
    "oxleaf_trees",
    "oxleaf_leaves",
    "oxleaf_localizations",
    "oxleaf_documents",
    "oxleaf_revisions",
    "oxleaf_index_text",
    "oxleaf_index_number",
    "oxleaf_index_datetime",
    "oxleaf_index_bool",
    "oxleaf_relations",
    "oxleaf_search_docs",
    "oxleaf_search",
    "oxleaf_index_state",
];

// --- The content `Lab/base` --------------------------------------------------------------------

/// The leaves of `Lab/base`, in creation order (which is also their `seq` order).
pub const LEAVES: [&str; 8] = [
    "lab.root",
    "lab.box",
    "lab.a",
    "lab.b",
    "lab.c",
    "lab.d",
    "lab.conf",
    "solo.root",
];

/// The fixed id of a name of `Lab/base`: `lab.a` and the other leaves.
pub fn id(name: &str) -> LeafId {
    LeafId::from_uuid(fixture_id(name)).expect("a fixture id is never nil")
}

/// The fixed id of `lab.asset1` or `lab.asset2`: two assets without rows in any asset table and
/// without search documents.
pub fn asset(name: &str) -> AssetId {
    AssetId::from_uuid(fixture_id(name)).expect("a fixture id is never nil")
}

/// The fixed id of revision `number` of a leaf on a site.
pub fn revision_id(leaf: &str, site: &str, number: u32) -> RevisionId {
    RevisionId::from_uuid(fixture_id(&format!("rev.{leaf}.{site}.{number}")))
        .expect("a fixture id is never nil")
}

/// The time `Lab/base` is written at; the app clock stands there.
pub fn base_time() -> DateTime<Utc> {
    "2026-12-01T12:00:00Z".parse().expect("a time")
}

/// The stamp of `Lab/base`: `System`, `Cli`, `2026-12-01T12:00:00Z`.
pub fn stamp() -> Stamp {
    Stamp {
        actor: StampActor::System,
        source: StampSource::Cli,
        at: base_time(),
        names: StampNames::default(),
    }
}

/// A document from a slug and a JSON object of fields.
pub fn document(slug: &str, fields: Value) -> Document {
    let Value::Object(fields) = fields else {
        panic!("the fields of a document are an object: {fields}")
    };
    Document {
        slug: slug.to_owned(),
        fields,
    }
}

/// The working drafts of `Lab/base` (for `lab.d` on `lab-en` the one it was created with; see
/// [`lab_d_draft`] for the one it holds), in the stored shapes of content-model.md: a field that
/// is not listed is not a member of the document.
pub fn fields(leaf: &str, site: &str) -> Value {
    let text = |words: &str| {
        json!({ "type": "doc", "content": [
            { "type": "paragraph", "content": [ { "type": "text", "text": words } ] }
        ] })
    };
    match (leaf, site) {
        ("lab.root", "lab-en") => json!({ "title": "Root" }),
        ("lab.root", "lab-nl") => json!({ "title": "Wortel" }),
        ("lab.root", "lab-de") => json!({ "title": "Wurzel" }),
        ("lab.box", "lab-en") => json!({ "title": "Box" }),
        ("lab.box", "lab-nl") => json!({ "title": "Doos" }),
        ("lab.a", "lab-en") => json!({
            "title": "Alpha",
            "code": "A-1",
            "rank": 3,
            "flag": true,
            "seen_at": "2026-11-03T10:00:00Z",
            "kind": "a",
            "tags": ["x", "y"],
            "mail": "alpha@lab.test",
            "body": text("Quick brown fox"),
            "note": "hidden words",
            "owner": id("lab.b"),
            "friends": [id("lab.b"), id("lab.c")],
            "picture": asset("lab.asset1"),
            "more": { "type": "page", "leaf": id("lab.c"), "text": null },
            "meta": { "score": 10, "label": "m" },
            "rows": [
                { "_uid": fixture_id("uid.lab.row1"), "target": id("lab.c"), "caption": "r1" }
            ],
            "blocks": [{
                "_uid": fixture_id("uid.lab.card1"),
                "_type": "card",
                "target": id("lab.b"),
                "image": asset("lab.asset2"),
                "text": { "type": "doc", "content": [
                    { "type": "paragraph", "content": [ {
                        "type": "text",
                        "text": "see",
                        "marks": [ { "type": "link", "attrs": { "type": "page", "leaf": id("lab.d") } } ]
                    } ] }
                ] }
            }]
        }),
        ("lab.a", "lab-nl") => json!({ "title": "Alfa", "code": "NL-1" }),
        ("lab.b", "lab-en") => json!({
            "title": "Bravo",
            "code": "B-2",
            "rank": 1,
            "flag": false,
            "seen_at": "2026-11-01T10:00:00Z",
            "kind": "b",
            "tags": ["z"],
            "meta": { "score": 20 }
        }),
        ("lab.c", "lab-en") => json!({ "title": "Charlie", "code": "c-3", "rank": 2 }),
        ("lab.d", "lab-en") => json!({
            "title": "Écho",
            "code": "D-4",
            "rank": 2,
            "seen_at": "2026-11-02T10:00:00Z",
            "kind": "a",
            "owner": id("lab.a")
        }),
        ("lab.conf", "lab-en") => json!({ "name": "Config", "value": "v1" }),
        ("solo.root", "solo-en") => json!({ "title": "Solo" }),
        _ => panic!("Lab/base has no localization of {leaf} on {site}"),
    }
}

/// The working draft `lab.d` holds on `lab-en`, rewritten after its publish.
pub fn lab_d_draft() -> Value {
    json!({
        "title": "Echo two",
        "code": "D-4",
        "rank": 5,
        "seen_at": "2026-11-02T10:00:00Z",
        "kind": "a",
        "friends": [id("lab.a")]
    })
}

/// Appends the next revision of a localization, copied from `from`, with the stamp of `Lab/base`.
async fn revise(tx: &mut Tx, leaf: &str, site: &str, number: u32, event: &str, from: DocKind) {
    let appended = tx
        .append_revision(
            id(leaf),
            site,
            NewRevision {
                id: revision_id(leaf, site, number),
                event: event.to_owned(),
                from,
                details: None,
                autosave_run: None,
                stamp: stamp(),
            },
        )
        .await
        .unwrap_or_else(|error| panic!("revision {number} of {leaf} on {site}: {error}"));
    assert_eq!(appended, number, "revision of {leaf} on {site}");
}

/// A leaf and its localizations in the group's site order; `published` lists the sites where
/// the working draft also becomes the live version. Every localization gets revision 1
/// (`created`), every live version revision 2 (`published`).
async fn leaf(
    tx: &mut Tx,
    name: &str,
    group: &str,
    content_type: &str,
    parent: ParentRef,
    sites: &[(&str, &str, bool)],
) {
    tx.create_leaf(NewLeaf {
        id: id(name),
        site_group: group.to_owned(),
        content_type: content_type.to_owned(),
        parent,
        index: None,
        stamp: stamp(),
    })
    .await
    .unwrap_or_else(|error| panic!("creating {name}: {error}"));
    for (site, slug, published) in sites {
        tx.create_localization(
            id(name),
            site,
            NewLocalization {
                document: document(slug, fields(name, site)),
                stamp: stamp(),
            },
        )
        .await
        .unwrap_or_else(|error| panic!("localizing {name} on {site}: {error}"));
        revise(tx, name, site, 1, "created", DocKind::Draft).await;
        if *published {
            tx.publish(id(name), site, PublishFrom::Draft, stamp())
                .await
                .unwrap_or_else(|error| panic!("publishing {name} on {site}: {error}"));
            revise(tx, name, site, 2, "published", DocKind::Live).await;
        }
    }
}

/// Writes the content `Lab/base` (storage.md "Test schemas") into an app with the schema `Lab`
/// and no content, in one transaction, with the stamp (`System`, `Cli`,
/// `2026-12-01T12:00:00Z`) and the app clock at that time.
pub async fn write_base(app: &TestApp) {
    app.clock().set(base_time());
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    let root = ParentRef::Leaf(id("lab.root"));
    let in_box = ParentRef::Leaf(id("lab.box"));

    let all = [
        ("lab-en", "", true),
        ("lab-nl", "", true),
        ("lab-de", "", true),
    ];
    leaf(
        &mut tx,
        "lab.root",
        "lab",
        "folder",
        ParentRef::SiteRoot,
        &all,
    )
    .await;
    let sites = [("lab-en", "box", true), ("lab-nl", "doos", false)];
    leaf(&mut tx, "lab.box", "lab", "folder", root, &sites).await;
    let sites = [("lab-en", "alpha", true), ("lab-nl", "alfa", false)];
    leaf(&mut tx, "lab.a", "lab", "item", in_box, &sites).await;
    let sites = [("lab-en", "bravo", true)];
    leaf(&mut tx, "lab.b", "lab", "item", in_box, &sites).await;
    let sites = [("lab-en", "charlie", false)];
    leaf(&mut tx, "lab.c", "lab", "item", in_box, &sites).await;
    let sites = [("lab-en", "echo", true)];
    leaf(&mut tx, "lab.d", "lab", "item", in_box, &sites).await;
    tx.write_draft(
        id("lab.d"),
        "lab-en",
        DraftWrite {
            expected: None,
            document: document("echo", lab_d_draft()),
            stamp: stamp(),
        },
    )
    .await
    .expect("the working draft of lab.d rewritten");
    revise(&mut tx, "lab.d", "lab-en", 3, "updated", DocKind::Draft).await;
    let sites = [("lab-en", "conf", true)];
    leaf(
        &mut tx,
        "lab.conf",
        "lab",
        "datum",
        ParentRef::DataRoot,
        &sites,
    )
    .await;
    let sites = [("solo-en", "", true)];
    leaf(
        &mut tx,
        "solo.root",
        "solo",
        "folder",
        ParentRef::SiteRoot,
        &sites,
    )
    .await;
    tx.commit().await.expect("Lab/base committed");
}

/// An app with the schema `Lab` holding the content `Lab/base`.
pub async fn base_app() -> TestApp {
    let app = TestApp::builder().configure(configure).build().await;
    write_base(&app).await;
    app
}

/// Every localization of `Lab/base` as (leaf, site, slug), in creation order.
pub const LOCALIZATIONS: [(&str, &str, &str); 12] = [
    ("lab.root", "lab-en", ""),
    ("lab.root", "lab-nl", ""),
    ("lab.root", "lab-de", ""),
    ("lab.box", "lab-en", "box"),
    ("lab.box", "lab-nl", "doos"),
    ("lab.a", "lab-en", "alpha"),
    ("lab.a", "lab-nl", "alfa"),
    ("lab.b", "lab-en", "bravo"),
    ("lab.c", "lab-en", "charlie"),
    ("lab.d", "lab-en", "echo"),
    ("lab.conf", "lab-en", "conf"),
    ("solo.root", "solo-en", ""),
];

/// The canonical JSON of docs/spec/storage.md 2.5, written here independently of storage's own:
/// no white space, object members sorted by key in code point order at every depth, scalars as
/// `serde_json` writes them, arrays in their order.
pub fn canonical(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            // UTF-8 byte order is code point order.
            keys.sort();
            let members: Vec<String> = keys
                .into_iter()
                .map(|key| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(key).expect("a key"),
                        canonical(&map[key])
                    )
                })
                .collect();
            format!("{{{}}}", members.join(","))
        }
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(canonical).collect();
            format!("[{}]", items.join(","))
        }
        scalar => serde_json::to_string(scalar).expect("a scalar"),
    }
}

/// The envelope of a document as storage.md 4.1 defines it: `format`, `slug` and `fields`.
pub fn envelope(document: &Document) -> Value {
    json!({
        "format": 1,
        "slug": document.slug,
        "fields": Value::Object(document.fields.clone()),
    })
}
