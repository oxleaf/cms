//! The demo content, run by `db:seed`: three images and twelve pages, articles, categories, a menu
//! and the settings, each published in English and Dutch.
//!
//! The content is written through Oxleaf's actions as the first administrator, through the CLI,
//! so every write is checked and audited as an editor's would be. It runs once: a second run finds
//! the home page and changes nothing.

use std::collections::BTreeMap;

use laravel::db::{self, col, seeder};
use laravel::storage::Bytes;
use laravel::time::Timestamp;
use oxleaf::action::{Actor, Dispatcher, Principal};
use oxleaf::asset::{AssetMeta, ImportAsset, ImportDerivatives, import};
use oxleaf::id::UserId;
use oxleaf::prelude::*;
use oxleaf::storage::{Storage, Variant};
use serde_json::{Value, json};

/// What the seeder says when it ran.
const CREATED: &str = "Demo content created: 12 leaves, 3 assets.";
/// What the seeder says when the content is already there.
const PRESENT: &str = "Demo content is already present.";
/// Why the seeder stops when nobody can own the content.
const NO_ADMINISTRATOR: &str =
    "No administrator found. Create one first: starter oxleaf:user --email <email> --name <name>";

/// The images of the demo content, with their alt texts in English and Dutch.
const IMAGES: [(&str, &[u8], &str, &str); 3] = [
    (
        "hero.jpg",
        include_bytes!("../database/seeders/assets/hero.jpg"),
        "Evening light over green hills",
        "Avondlicht boven groene heuvels",
    ),
    (
        "team.jpg",
        include_bytes!("../database/seeders/assets/team.jpg"),
        "A soft green circle on a light background",
        "Een zachte groene cirkel op een lichte achtergrond",
    ),
    (
        "news.jpg",
        include_bytes!("../database/seeders/assets/news.jpg"),
        "A warm rust-brown gradient",
        "Een warm roestbruin verloop",
    ),
];

/// Creates the demo content.
#[seeder(default)]
pub async fn demo_content() -> laravel::Result<()> {
    let Some(user) = first_administrator().await? else {
        return Err(laravel::Error::msg(NO_ADMINISTRATOR));
    };
    let storage = laravel::resolve::<dyn Storage>().await?;
    for site in ["en", "nl"] {
        if oxleaf::query::by_path(&*storage, site, "/", Variant::Draft)
            .await
            .map_err(oxleaf_error)?
            .is_some()
        {
            println!("{PRESENT}");
            return Ok(());
        }
    }

    let now = oxleaf::clock::now();
    let [hero, team, news] = import_images(&*storage, user, now).await?;
    let demo = Demo {
        dispatcher: laravel::resolve::<Dispatcher>().await?,
        principal: Principal::cli_user(user),
    };
    demo.leaves(now, &hero, &team, &news).await?;

    println!("{CREATED}");
    Ok(())
}

/// The active user with the earliest creation time who is an administrator of the site group
/// `main`; on equal times, the lowest email.
async fn first_administrator() -> laravel::Result<Option<UserId>> {
    let id: Option<UserId> = db::table("oxleaf_users as u")
        .join(
            "oxleaf_role_assignments as a",
            col("a.user_id").eq(col("u.id")),
        )
        .filter(
            col("u.status").eq("active")
                & col("a.role").eq("administrator")
                & col("a.site_group").eq("main")
                & col("a.site").is_null(),
        )
        .order_by(col("u.created_at").asc())
        .order_by(col("u.email").asc())
        .value("u.id")
        .await?;
    Ok(id)
}

/// Imports the three images into the folder `demo`, with their transforms.
async fn import_images(
    storage: &dyn Storage,
    user: UserId,
    now: Timestamp,
) -> laravel::Result<[AssetId; 3]> {
    let mut tx = storage.begin().await.map_err(oxleaf_error)?;
    let mut ids = Vec::new();
    for (filename, bytes, en, nl) in IMAGES {
        let meta = BTreeMap::from([
            (
                "en".to_owned(),
                AssetMeta {
                    alt: en.to_owned(),
                    title: String::new(),
                },
            ),
            (
                "nl".to_owned(),
                AssetMeta {
                    alt: nl.to_owned(),
                    title: String::new(),
                },
            ),
        ]);
        let asset = import(
            &mut tx,
            ImportAsset {
                id: AssetId::new(),
                filename: filename.to_owned(),
                folder: "demo".to_owned(),
                bytes: Bytes::from_static(bytes),
                meta,
                credit: String::new(),
                focal_point: None,
                uploaded_by: Actor::User { user },
                created_at: now,
                derivatives: ImportDerivatives::All,
                trashed: None,
            },
        )
        .await
        .map_err(oxleaf_error)?;
        ids.push(asset.id);
    }
    tx.commit().await.map_err(oxleaf_error)?;
    Ok([ids[0], ids[1], ids[2]])
}

/// A leaf's content on one site: its slug (none keeps the default) and its fields.
struct Localized {
    slug: Option<&'static str>,
    fields: Value,
}

fn on(slug: &'static str, fields: Value) -> Localized {
    Localized {
        slug: Some(slug),
        fields,
    }
}

/// The actions the demo content is written with.
struct Demo {
    dispatcher: laravel::container::Inject<Dispatcher>,
    principal: Principal,
}

impl Demo {
    async fn leaves(
        &self,
        now: Timestamp,
        hero: &AssetId,
        team: &AssetId,
        news_image: &AssetId,
    ) -> laravel::Result<()> {
        // The home page links to the contact page, which is created below it, so its call to
        // action is added once that page exists.
        let home_intro = |nl: bool| {
            json!([
                block(
                    "hero",
                    json!({
                        "heading": pick(nl, "Welcome to Oxleaf", "Welkom bij Oxleaf"),
                        "subheading": pick(nl, "A small CMS for sites that are built in code", "Een klein CMS voor sites die in code gebouwd zijn"),
                        "image": hero.to_string(),
                    })
                ),
                block(
                    "text",
                    json!({
                        "body": rich(&[pick(nl,
                            "This is the demo content of the starter kit. Change it in the admin, or remove it and start your own.",
                            "Dit is de demo-inhoud van de starterkit. Pas hem aan in de admin, of verwijder hem en begin je eigen site.")]),
                    })
                ),
            ])
        };
        let home = self
            .create(
                None,
                "page",
                None,
                json!({ "title": "Welcome to Oxleaf", "blocks": home_intro(false) }),
            )
            .await?;
        let home_nl = self
            .call("leaf_enable", json!({ "leaf": home.0, "site": "nl" }))
            .await?;

        let about = self
            .leaf(
                Some(&home.0),
                "page",
                on("about", json!({
                    "title": "About",
                    "blocks": [
                        block("text", json!({ "body": rich(&["We build sites with Oxleaf and Laravel Rust."]) })),
                        columns(&["Content lives in pages, articles and blocks that you declare in code."], team, "The team"),
                        block("quote", json!({ "quote": "Fast to run, fast to ship.", "author": "The Oxleaf team" })),
                    ],
                })),
                on("over-ons", json!({
                    "title": "Over ons",
                    "blocks": [
                        block("text", json!({ "body": rich(&["Wij bouwen sites met Oxleaf en Laravel Rust."]) })),
                        columns(&["Inhoud staat in pagina's, artikelen en blokken die je in code declareert."], team, "Het team"),
                        block("quote", json!({ "quote": "Snel in gebruik, snel live.", "author": "Het Oxleaf-team" })),
                    ],
                })),
            )
            .await?;
        let news = self
            .leaf(
                Some(&home.0),
                "page",
                on("news", json!({ "title": "News" })),
                on("nieuws", json!({ "title": "Nieuws" })),
            )
            .await?;
        let categories = self
            .leaf(
                Some(&home.0),
                "page",
                on("categories", json!({ "title": "Categories" })),
                on("categorieen", json!({ "title": "Categorieën" })),
            )
            .await?;
        let updates = self
            .leaf(
                Some(&categories),
                "category",
                on(
                    "updates",
                    json!({ "title": "Updates", "description": "What is new in the project." }),
                ),
                on(
                    "updates",
                    json!({ "title": "Updates", "description": "Wat er nieuw is in het project." }),
                ),
            )
            .await?;
        let guides = self
            .leaf(
                Some(&categories),
                "category",
                on(
                    "guides",
                    json!({ "title": "Guides", "description": "How to work with the site." }),
                ),
                on(
                    "gidsen",
                    json!({ "title": "Gidsen", "description": "Hoe je met de site werkt." }),
                ),
            )
            .await?;

        let articles = [
            (
                (
                    "hello-world",
                    "Hello world",
                    "The first article of this site.",
                    "This site runs on Oxleaf.",
                    "Read more",
                ),
                (
                    "hallo-wereld",
                    "Hallo wereld",
                    "Het eerste artikel van deze site.",
                    "Deze site draait op Oxleaf.",
                    "Lees meer",
                ),
                &updates,
                3,
                Some(news_image),
                &about,
            ),
            (
                (
                    "editing-content",
                    "Editing content",
                    "How editors change pages and articles.",
                    "Editors work in the admin at /admin.",
                    "about this site",
                ),
                (
                    "inhoud-bewerken",
                    "Inhoud bewerken",
                    "Hoe redacteuren pagina's en artikelen aanpassen.",
                    "Redacteuren werken in de admin op /admin.",
                    "over deze site",
                ),
                &guides,
                2,
                None,
                &about,
            ),
            (
                (
                    "going-live",
                    "Going live",
                    "What a deploy of this site runs.",
                    "A deploy migrates the database and then the content.",
                    "the categories",
                ),
                (
                    "live-gaan",
                    "Live gaan",
                    "Wat een deploy van deze site uitvoert.",
                    "Een deploy migreert de database en daarna de inhoud.",
                    "de categorieën",
                ),
                &guides,
                1,
                None,
                &categories,
            ),
        ];
        for (
            (en_slug, en_title, en_summary, en_text, en_link),
            (nl_slug, nl_title, nl_summary, nl_text, nl_link),
            category,
            days,
            image,
            target,
        ) in articles
        {
            let published_at = at_nine(now, days);
            self.leaf(
                Some(&news),
                "article",
                on(
                    en_slug,
                    json!({
                        "title": en_title,
                        "summary": en_summary,
                        "published_at": published_at,
                        "category": category,
                        "hero_image": image.map(ToString::to_string),
                        "body": body(en_text, "Find out more ", en_link, target),
                    }),
                ),
                on(
                    nl_slug,
                    json!({
                        "title": nl_title,
                        "summary": nl_summary,
                        "body": body(nl_text, "Lees verder ", nl_link, target),
                    }),
                ),
            )
            .await?;
        }

        let contact = self
            .leaf(
                Some(&home.0),
                "page",
                on("contact", json!({
                    "title": "Contact",
                    "blocks": [block("text", json!({ "body": rich(&["Write to hello@example.com."]) }))],
                })),
                on("contact", json!({
                    "title": "Contact",
                    "blocks": [block("text", json!({ "body": rich(&["Schrijf naar hello@example.com."]) }))],
                })),
            )
            .await?;

        // The home page gets its call to action, then goes live on both sites.
        let mut blocks = home_intro(false);
        push(
            &mut blocks,
            block(
                "cta",
                json!({ "label": "Get in touch", "link": page_link(&contact) }),
            ),
        );
        let version = self
            .update(&home.0, "en", home.1, None, json!({ "blocks": blocks }))
            .await?;
        self.publish(&home.0, "en", version).await?;
        let mut blocks = home_intro(true);
        push(
            &mut blocks,
            block(
                "cta",
                json!({ "label": "Neem contact op", "link": page_link(&contact) }),
            ),
        );
        let version = self
            .update(
                &home.0,
                "nl",
                home_nl["version"].clone(),
                None,
                json!({ "title": "Welkom bij Oxleaf", "blocks": blocks }),
            )
            .await?;
        self.publish(&home.0, "nl", version).await?;

        let menu = |labels: [&str; 4]| {
            let targets = [&home.0, &about, &news, &contact];
            json!(labels
                .iter()
                .zip(targets)
                .map(|(label, target)| json!({ "_uid": uid(), "label": label, "link": page_link(target) }))
                .collect::<Vec<_>>())
        };
        let english = menu(["Home", "About", "News", "Contact"]);
        let dutch = with_uids_of(&english, menu(["Home", "Over ons", "Nieuws", "Contact"]));
        self.leaf(
            None,
            "menu",
            on(
                "main-menu",
                json!({ "title": "Main menu", "items": english }),
            ),
            Localized {
                slug: None,
                fields: json!({ "title": "Hoofdmenu", "items": dutch }),
            },
        )
        .await?;

        self.leaf(
            None,
            "settings",
            on("settings", json!({
                "title": "Settings",
                "site_name": "Oxleaf Starter",
                "contact_email": "hello@example.com",
                "social_links": [{
                    "_uid": uid(),
                    "network": "github",
                    "link": { "type": "url", "url": "https://github.com/oxleaf", "new_tab": false, "text": null },
                }],
            })),
            Localized { slug: None, fields: json!({ "title": "Instellingen" }) },
        )
        .await?;
        Ok(())
    }

    /// Creates a leaf on `en` and publishes it, then enables it on `nl` as a copy, saves its Dutch
    /// slug and texts and publishes it there.
    async fn leaf(
        &self,
        parent: Option<&String>,
        content_type: &str,
        en: Localized,
        nl: Localized,
    ) -> laravel::Result<String> {
        let (leaf, version) = self
            .create(parent, content_type, en.slug, en.fields)
            .await?;
        self.publish(&leaf, "en", version).await?;
        let enabled = self
            .call("leaf_enable", json!({ "leaf": leaf, "site": "nl" }))
            .await?;
        let version = self
            .update(&leaf, "nl", enabled["version"].clone(), nl.slug, nl.fields)
            .await?;
        self.publish(&leaf, "nl", version).await?;
        Ok(leaf)
    }

    /// Creates a leaf on `en`: its id and version.
    async fn create(
        &self,
        parent: Option<&String>,
        content_type: &str,
        slug: Option<&str>,
        fields: Value,
    ) -> laravel::Result<(String, Value)> {
        let mut input = json!({ "site": "en", "content_type": content_type, "parent": parent, "fields": fields });
        if let Some(slug) = slug {
            input["slug"] = json!(slug);
        }
        let created = self.call("leaf_create", input).await?;
        Ok((text(&created["leaf"]), created["version"].clone()))
    }

    /// Saves a working draft: its new version.
    async fn update(
        &self,
        leaf: &str,
        site: &str,
        version: Value,
        slug: Option<&str>,
        fields: Value,
    ) -> laravel::Result<Value> {
        let mut input =
            json!({ "leaf": leaf, "site": site, "base_version": version, "fields": fields });
        if let Some(slug) = slug {
            input["slug"] = json!(slug);
        }
        Ok(self.call("leaf_update", input).await?["version"].clone())
    }

    async fn publish(&self, leaf: &str, site: &str, version: Value) -> laravel::Result<()> {
        self.call(
            "leaf_publish",
            json!({ "leaf": leaf, "site": site, "base_version": version }),
        )
        .await
        .map(drop)
    }

    async fn call(&self, action: &str, input: Value) -> laravel::Result<Value> {
        self.dispatcher
            .dispatch_json(&self.principal, action, input)
            .await
            .map_err(|error| laravel::Error::msg(format!("{action}: {error}")))
    }
}

/// `days` days before `now`, at 09:00 UTC.
fn at_nine(now: Timestamp, days: i64) -> String {
    const DAY: i64 = 24 * 60 * 60;
    let day = now.as_second().div_euclid(DAY) - days;
    Timestamp::from_second(day * DAY + 9 * 60 * 60)
        .map_or_else(|_| now.to_string(), |at| at.to_string())
}

fn pick<'a>(dutch: bool, en: &'a str, nl: &'a str) -> &'a str {
    if dutch { nl } else { en }
}

/// A new `_uid` for a block or a list item.
fn uid() -> String {
    LeafId::new().to_string()
}

fn block(block_type: &str, fields: Value) -> Value {
    let mut block = json!({ "_uid": uid(), "_type": block_type });
    if let (Some(block), Some(fields)) = (block.as_object_mut(), fields.as_object()) {
        block.extend(fields.clone());
    }
    block
}

/// Two columns: a text, and an image with a caption.
fn columns(text: &[&str], image: &AssetId, caption: &str) -> Value {
    block(
        "columns",
        json!({
            "columns": [
                block("column", json!({ "content": [block("text", json!({ "body": rich(text) }))] })),
                block("column", json!({ "content": [block("image", json!({ "image": image.to_string(), "caption": caption }))] })),
            ],
        }),
    )
}

fn push(list: &mut Value, item: Value) {
    if let Some(list) = list.as_array_mut() {
        list.push(item);
    }
}

/// The Dutch items with the `_uid`s of the English ones, so an item is the same item on both sites.
fn with_uids_of(english: &Value, mut dutch: Value) -> Value {
    if let (Some(english), Some(items)) = (english.as_array(), dutch.as_array_mut()) {
        for (item, source) in items.iter_mut().zip(english) {
            item["_uid"] = source["_uid"].clone();
        }
    }
    dutch
}

/// Rich text of one paragraph per text.
fn rich(paragraphs: &[&str]) -> Value {
    json!({
        "type": "doc",
        "content": paragraphs
            .iter()
            .map(|text| json!({ "type": "paragraph", "content": [{ "type": "text", "text": text }] }))
            .collect::<Vec<_>>(),
    })
}

/// An article body: a paragraph, then a paragraph with an internal link.
fn body(text: &str, lead: &str, link: &str, target: &str) -> Value {
    json!({
        "type": "doc",
        "content": [
            { "type": "paragraph", "content": [{ "type": "text", "text": text }] },
            { "type": "paragraph", "content": [
                { "type": "text", "text": lead },
                { "type": "text", "text": link, "marks": [{ "type": "link", "attrs": { "type": "page", "leaf": target } }] },
                { "type": "text", "text": "." },
            ] },
        ],
    })
}

fn page_link(leaf: &str) -> Value {
    json!({ "type": "page", "leaf": leaf, "text": null })
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn oxleaf_error(error: impl std::fmt::Display) -> laravel::Error {
    laravel::Error::msg(error.to_string())
}
