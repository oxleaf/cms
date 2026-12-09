//! The seed `site-c`: one administrator, three assets and 38 leaves per brand, loaded with
//! `oxleaf:fixture:load site-c` into an empty, migrated database.
//!
//! | Time | What |
//! |---|---|
//! | 2026-11-10 08:00 | `user.casey`, administrator of both groups |
//! | 2026-11-10 08:30 | the folder `site-c` and the three assets, uploaded by `user.casey` |
//! | 2026-11-10 09:00 | per brand, every leaf on its main site, in tree order, by `user.casey` through the CLI |
//! | 2026-11-10 09:05 | the publish of every leaf on the main site but `campaign` |
//! | 2026-11-10 09:10 | the pro site's localizations: copies of the main site's documents |
//! | 2026-11-10 09:15 | their publish |
//!
//! Symbolic names: `leaf.<group>.<name>` for the leaves (`leaf.north.home`), and
//! `uid.<group>.<leaf>.<n>` for blocks and list items, `<n>` their position path from 1
//! (`uid.north.home.9.2.1`). A text value the fixture does not name is the leaf's title followed by
//! a full stop; an empty relation, asset or link field that must hold something points at
//! `asset.cPhoto`, at the brand's home or at the first leaf of the type it needs.

use oxleaf::action::Source;
use oxleaf::testing::SeedUser;
use oxleaf::testing::seed::{BoxFuture, By, SeedWriter};
use serde_json::{Value, json};

const CASEY: By = By::User("user.casey");

/// The asset files, embedded so that the binary loads the seed from any directory.
const PHOTO: &[u8] = include_bytes!("../seed/assets/photo.jpg");
const LOGO: &[u8] = include_bytes!("../seed/assets/logo.png");
const BROCHURE: &[u8] = include_bytes!("../seed/assets/brochure.pdf");

/// Loads the seed through the writer.
pub fn load(mut seed: SeedWriter<'_>) -> BoxFuture<'_, ()> {
    Box::pin(async move { write(&mut seed).await })
}

async fn write(seed: &mut SeedWriter<'_>) {
    seed.at("2026-11-10T08:00:00Z");
    seed.user(
        "user.casey",
        SeedUser {
            name: "Casey Admin",
            email: "casey@site-c.test",
            admin_language: "en",
            assignments: vec![
                ("administrator", "north", None),
                ("administrator", "south", None),
            ],
        },
        "active",
        None,
    )
    .await;

    seed.at("2026-11-10T08:30:00Z");
    seed.folder("site-c").await;
    seed.asset(
        "asset.cPhoto",
        "site-c/photo.jpg",
        PHOTO,
        (50, 50),
        &[],
        CASEY,
    )
    .await;
    seed.asset("asset.cLogo", "site-c/logo.png", LOGO, (50, 50), &[], CASEY)
        .await;
    seed.asset(
        "asset.cBrochure",
        "site-c/brochure.pdf",
        BROCHURE,
        (50, 50),
        &[],
        CASEY,
    )
    .await;

    seed.source(Source::Cli);
    for brand in [Brand::North, Brand::South] {
        let leaves = leaves(brand);
        let main = brand.site("main");
        let pro = brand.site("pro");

        seed.at("2026-11-10T09:00:00Z");
        for leaf in &leaves {
            seed.leaf(
                &leaf.name,
                leaf.content_type,
                leaf.parent.as_deref(),
                &main,
                &leaf.slug,
                leaf.fields.clone(),
                CASEY,
            )
            .await;
        }
        seed.at("2026-11-10T09:05:00Z");
        for leaf in leaves.iter().filter(|leaf| leaf.published) {
            seed.publish(&leaf.name, &main, CASEY).await;
        }
        seed.at("2026-11-10T09:10:00Z");
        for leaf in leaves.iter().filter(|leaf| leaf.on_pro) {
            seed.localize(&leaf.name, &pro, &leaf.slug, leaf.fields.clone(), CASEY)
                .await;
        }
        seed.at("2026-11-10T09:15:00Z");
        for leaf in leaves.iter().filter(|leaf| leaf.on_pro) {
            seed.publish(&leaf.name, &pro, CASEY).await;
        }
    }
}

/// One of the two brands, each a site group.
#[derive(Clone, Copy)]
enum Brand {
    North,
    South,
}

impl Brand {
    /// The site group's handle, which is also the second part of the symbolic names.
    const fn group(self) -> &'static str {
        match self {
            Brand::North => "north",
            Brand::South => "south",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Brand::North => "North",
            Brand::South => "South",
        }
    }

    /// The letter of the brand's article numbers.
    const fn letter(self) -> char {
        match self {
            Brand::North => 'N',
            Brand::South => 'S',
        }
    }

    /// The brand's main or pro site.
    fn site(self, kind: &str) -> String {
        format!("{}-{kind}", self.group())
    }
}

/// One leaf of a brand: created on the main site, published there unless it is `campaign`, and
/// copied to the pro site when it is one of the thirteen leaves the pro site has.
struct SeedLeaf {
    name: String,
    content_type: &'static str,
    parent: Option<String>,
    slug: String,
    fields: Value,
    published: bool,
    on_pro: bool,
}

/// The leaves the pro site has too.
const ON_PRO: [&str; 13] = [
    "home",
    "about",
    "contact",
    "products",
    "cat-a",
    "cat-b",
    "p1",
    "p2",
    "p3",
    "p4",
    "navigation",
    "footer",
    "settings",
];

/// Builds the documents of one brand's leaves; names are short (`home`, `p1`) inside it.
struct Leaves {
    brand: Brand,
    leaves: Vec<SeedLeaf>,
}

impl Leaves {
    fn name(&self, short: &str) -> String {
        format!("leaf.{}.{short}", self.brand.group())
    }

    /// `"@id:<the leaf's symbolic name>"`.
    fn id(&self, short: &str) -> Value {
        Value::String(format!("@id:{}", self.name(short)))
    }

    /// An internal link to one of the brand's leaves.
    fn page_link(&self, short: &str) -> Value {
        json!({ "type": "page", "leaf": self.id(short), "text": null })
    }

    /// The `_uid` of a block or list item of a leaf at a position path.
    fn uid(&self, leaf: &str, path: &str) -> Value {
        Value::String(format!("@id:uid.{}.{leaf}.{path}", self.brand.group()))
    }

    fn add(
        &mut self,
        short: &str,
        content_type: &'static str,
        parent: Option<&str>,
        slug: &str,
        fields: Value,
    ) {
        self.leaves.push(SeedLeaf {
            name: self.name(short),
            content_type,
            parent: parent.map(|parent| self.name(parent)),
            slug: slug.to_owned(),
            fields,
            published: short != "campaign",
            on_pro: ON_PRO.contains(&short),
        });
    }
}

/// A rich text value of one paragraph holding `text`.
fn rich(text: &str) -> Value {
    json!({
        "type": "doc",
        "content": [ { "type": "paragraph", "content": [ { "type": "text", "text": text } ] } ]
    })
}

/// The SEO fields of a leaf with the title `title`.
fn seo(title: &str) -> Value {
    json!({ "meta_title": format!("{title}."), "meta_description": format!("{title}.") })
}

const PHOTO_ID: &str = "@id:asset.cPhoto";
const LOGO_ID: &str = "@id:asset.cLogo";

/// The leaves of a brand in tree order: the order of the `leaf` calls under each parent.
fn leaves(brand: Brand) -> Vec<SeedLeaf> {
    let mut l = Leaves {
        brand,
        leaves: Vec::new(),
    };
    let home_title = format!("{} home", brand.name());
    let home = home(&l, &home_title);
    l.add("home", "home-page", None, "", home);

    let about = content_page(&l, "about", "About");
    l.add("about", "content-page", Some("home"), "about", about);
    let team = content_page(&l, "team", "Team");
    l.add("team", "content-page", Some("about"), "team", team);
    l.add(
        "terms",
        "legal-page",
        Some("home"),
        "terms",
        json!({ "title": "Terms", "body": rich("Terms."), "seo": seo("Terms") }),
    );
    l.add(
        "campaign",
        "landing-page",
        Some("home"),
        "campaign",
        json!({ "title": "Campaign", "seo": seo("Campaign") }),
    );
    let contact = json!({
        "title": "Contact",
        "intro": rich("Contact."),
        "departments": [
            { "_uid": l.uid("contact", "1"), "label": "Contact." },
            { "_uid": l.uid("contact", "2"), "label": "Contact." },
        ],
        "locations": [l.id("loc-1"), l.id("loc-2")],
        "seo": seo("Contact"),
    });
    l.add("contact", "contact-page", Some("home"), "contact", contact);

    l.add(
        "news",
        "overview-page",
        Some("home"),
        "news",
        overview("News", "news"),
    );
    for n in 1..=3_u32 {
        let short = format!("news-{n}");
        let title = format!("Article {n}");
        let author = if n % 2 == 1 { "author-1" } else { "author-2" };
        let topics: Vec<Value> = match n {
            1 => vec![l.id("topic-1")],
            2 => vec![l.id("topic-1"), l.id("topic-2")],
            _ => vec![l.id("topic-3")],
        };
        let blocks = if n == 1 {
            json!([
                { "_uid": l.uid(&short, "1"), "_type": "text", "body": rich(&format!("{title}.")) },
                { "_uid": l.uid(&short, "2"), "_type": "quote", "quote": format!("{title}."), "author": format!("{title}.") },
            ])
        } else {
            json!([])
        };
        let article = json!({
            "title": title,
            "summary": format!("{title}."),
            "published_at": format!("2026-11-{:02}T09:00:00Z", 1 + 7 * (n - 1)),
            "author": l.id(author),
            "topics": topics,
            "body": rich(&format!("{title}.")),
            "blocks": blocks,
            "seo": seo(&title),
        });
        l.add(
            &short,
            "news-article",
            Some("news"),
            &format!("article-{n}"),
            article,
        );
    }

    l.add(
        "products",
        "overview-page",
        Some("home"),
        "products",
        overview("Products", "products"),
    );
    for (short, slug, title, order) in [
        ("cat-a", "category-a", "Category A", 1),
        ("cat-b", "category-b", "Category B", 2),
    ] {
        l.add(
            short,
            "product-category",
            Some("products"),
            slug,
            json!({ "title": title, "description": rich(&format!("{title}.")), "sort_order": order }),
        );
    }
    for (n, parent, price) in [
        (1_u32, "cat-a", json!(19.95)),
        (2, "cat-a", json!(49)),
        (3, "cat-b", json!(120.5)),
        (4, "cat-b", json!(0)),
    ] {
        let product = product(&l, n, &price);
        l.add(
            &format!("p{n}"),
            "product",
            Some(parent),
            &format!("product-{n}"),
            product,
        );
    }

    l.add(
        "locations",
        "overview-page",
        Some("home"),
        "locations",
        overview("Locations", "locations"),
    );
    for n in 1..=2_u32 {
        let location = location(&l, n);
        l.add(
            &format!("loc-{n}"),
            "location",
            Some("locations"),
            &format!("location-{n}"),
            location,
        );
    }

    l.add(
        "events",
        "overview-page",
        Some("home"),
        "events",
        overview("Events", "events"),
    );
    l.add(
        "event-1",
        "event",
        Some("events"),
        "open-day",
        json!({
            "title": "Open day",
            "starts_at": "2026-12-12T09:00:00Z",
            "location": l.id("loc-1"),
            "description": rich("Open day."),
            "seo": seo("Open day"),
        }),
    );

    l.add(
        "jobs",
        "overview-page",
        Some("home"),
        "jobs",
        overview("Jobs", "vacancies"),
    );
    l.add(
        "vacancy-1",
        "vacancy",
        Some("jobs"),
        "service-engineer",
        json!({
            "title": "Service engineer",
            "department": "service",
            "hours_per_week": 32,
            "apply_email": format!("jobs@{}.site-c.test", brand.group()),
            "description": rich("Service engineer."),
            "seo": seo("Service engineer"),
        }),
    );

    l.add(
        "stories",
        "overview-page",
        Some("home"),
        "stories",
        overview("Stories", "stories"),
    );
    l.add(
        "story-1",
        "story",
        Some("stories"),
        "story-1",
        json!({
            "title": "Story 1",
            "customer_name": "Story 1.",
            "quote": "Story 1.",
            "products": [l.id("p1"), l.id("p4")],
            "seo": seo("Story 1"),
        }),
    );

    // Under `/_data`.
    let items: Vec<Value> = [
        ("home", home_title.as_str()),
        ("about", "About"),
        ("news", "News"),
        ("products", "Products"),
        ("contact", "Contact"),
    ]
    .iter()
    .enumerate()
    .map(|(i, (short, label))| {
        json!({
            "_uid": l.uid("navigation", &(i + 1).to_string()),
            "label": label,
            "link": l.page_link(short),
        })
    })
    .collect();
    let navigation = json!({ "title": "Navigation", "items": items });
    l.add("navigation", "navigation", None, "navigation", navigation);
    l.add(
        "footer",
        "footer",
        None,
        "footer",
        json!({ "title": "Footer", "tagline": "Footer.", "legal": rich("Footer.") }),
    );
    l.add(
        "settings",
        "site-settings",
        None,
        "settings",
        json!({
            "title": "Settings",
            "site_name": "Settings.",
            "address": { "street": "Settings.", "postal_code": "1000 AA", "city": "Settings." },
        }),
    );
    for n in 1..=2_u32 {
        let title = format!("Author {n}");
        l.add(
            &format!("author-{n}"),
            "author",
            None,
            &format!("author-{n}"),
            json!({ "title": title, "role": format!("{title}."), "bio": format!("{title}.") }),
        );
    }
    for n in 1..=3_u32 {
        l.add(
            &format!("topic-{n}"),
            "topic",
            None,
            &format!("topic-{n}"),
            json!({ "title": format!("Topic {n}") }),
        );
    }
    for n in 1..=4_u32 {
        let title = format!("Question {n}");
        l.add(
            &format!("faq-{n}"),
            "faq-item",
            None,
            &format!("faq-{n}"),
            json!({ "title": title, "answer": rich(&format!("{title}.")) }),
        );
    }
    l.leaves
}

/// An overview page that lists `lists`.
fn overview(title: &str, lists: &str) -> Value {
    json!({ "title": title, "lists": lists, "intro": rich(&format!("{title}.")), "seo": seo(title) })
}

/// A content page with one text block.
fn content_page(l: &Leaves, short: &str, title: &str) -> Value {
    let text = format!("{title}.");
    json!({
        "title": title,
        "intro": text,
        "blocks": [ { "_uid": l.uid(short, "1"), "_type": "text", "body": rich(&text) } ],
        "seo": seo(title),
    })
}

/// The home page: one block of each of the 17 page blocks, in the order of the block set, with
/// a button row of two buttons, two columns (a text; an image and a quote) and an accordion of
/// two items (a text; an image).
fn home(l: &Leaves, title: &str) -> Value {
    let text = format!("{title}.");
    let uid = |path: &str| l.uid("home", path);
    let blocks = json!([
        { "_uid": uid("1"), "_type": "hero", "heading": text, "subheading": text },
        { "_uid": uid("2"), "_type": "text", "body": rich(&text) },
        { "_uid": uid("3"), "_type": "image", "image": PHOTO_ID, "caption": text },
        { "_uid": uid("4"), "_type": "gallery", "images": [PHOTO_ID, LOGO_ID] },
        { "_uid": uid("5"), "_type": "video-embed", "url": l.page_link("home"), "title": text },
        { "_uid": uid("6"), "_type": "quote", "quote": text, "author": text },
        {
            "_uid": uid("7"), "_type": "call-to-action",
            "heading": text, "body": text, "link": l.page_link("home")
        },
        {
            "_uid": uid("8"), "_type": "button-row",
            "buttons": [
                { "_uid": uid("8.1"), "_type": "button", "label": text, "link": l.page_link("home") },
                { "_uid": uid("8.2"), "_type": "button", "label": text, "link": l.page_link("home") },
            ]
        },
        {
            "_uid": uid("9"), "_type": "columns",
            "columns": [
                {
                    "_uid": uid("9.1"), "_type": "column",
                    "content": [ { "_uid": uid("9.1.1"), "_type": "text", "body": rich(&text) } ]
                },
                {
                    "_uid": uid("9.2"), "_type": "column",
                    "content": [
                        { "_uid": uid("9.2.1"), "_type": "image", "image": PHOTO_ID, "caption": text },
                        { "_uid": uid("9.2.2"), "_type": "quote", "quote": text, "author": text },
                    ]
                },
            ]
        },
        {
            "_uid": uid("10"), "_type": "accordion", "heading": text,
            "items": [
                {
                    "_uid": uid("10.1"), "_type": "accordion-item", "title": text,
                    "content": [ { "_uid": uid("10.1.1"), "_type": "text", "body": rich(&text) } ]
                },
                {
                    "_uid": uid("10.2"), "_type": "accordion-item", "title": text,
                    "content": [
                        { "_uid": uid("10.2.1"), "_type": "image", "image": PHOTO_ID, "caption": text }
                    ]
                },
            ]
        },
        { "_uid": uid("11"), "_type": "card-grid", "heading": text, "cards": [l.id("about")] },
        { "_uid": uid("12"), "_type": "product-highlight", "product": l.id("p1"), "note": text },
        { "_uid": uid("13"), "_type": "location-map", "locations": [l.id("loc-1")] },
        { "_uid": uid("14"), "_type": "faq-list", "heading": text, "items": [l.id("faq-1")] },
        {
            "_uid": uid("15"), "_type": "table", "caption": text,
            "rows": [ { "_uid": uid("15.1"), "c1": text, "c2": text, "c3": text, "c4": text } ]
        },
        { "_uid": uid("16"), "_type": "downloads", "heading": text, "files": [PHOTO_ID] },
        {
            "_uid": uid("17"), "_type": "usp-bar",
            "items": [
                { "_uid": uid("17.1"), "icon": "check", "text": text },
                { "_uid": uid("17.2"), "icon": "check", "text": text },
            ]
        },
    ]);
    json!({
        "title": title,
        "hero_heading": text,
        "intro": rich(&text),
        "blocks": blocks,
        "seo": seo(title),
    })
}

/// Product `n` of the brand: its article number, three specification rows and one image;
/// product 1 relates to products 2 and 3 and has a table of two rows and an accordion.
fn product(l: &Leaves, n: u32, price: &Value) -> Value {
    let short = format!("p{n}");
    let title = format!("Product {n}");
    let text = format!("{title}.");
    let specs: Vec<Value> = (1..=3)
        .map(|row| {
            json!({ "_uid": l.uid(&short, &row.to_string()), "label": text, "value": text, "unit": text })
        })
        .collect();
    let (related, blocks) = if n == 1 {
        (
            json!([l.id("p2"), l.id("p3")]),
            json!([
                {
                    "_uid": l.uid(&short, "4"), "_type": "table", "caption": text,
                    "rows": [
                        { "_uid": l.uid(&short, "4.1"), "c1": text, "c2": text, "c3": text, "c4": text },
                        { "_uid": l.uid(&short, "4.2"), "c1": text, "c2": text, "c3": text, "c4": text },
                    ]
                },
                {
                    "_uid": l.uid(&short, "5"), "_type": "accordion", "heading": text,
                    "items": [ {
                        "_uid": l.uid(&short, "5.1"), "_type": "accordion-item", "title": text,
                        "content": [ { "_uid": l.uid(&short, "5.1.1"), "_type": "text", "body": rich(&text) } ]
                    } ]
                },
            ]),
        )
    } else {
        (json!([]), json!([]))
    };
    json!({
        "title": title,
        "sku": format!("{}-{n:03}", l.brand.letter()),
        "price": price,
        "images": [PHOTO_ID],
        "description": rich(&text),
        "specs": specs,
        "related": related,
        "blocks": blocks,
        "seo": seo(&title),
    })
}

/// Location `n` of the brand: an address and seven rows of opening hours, closed on Sunday.
fn location(l: &Leaves, n: u32) -> Value {
    let short = format!("loc-{n}");
    let title = format!("Location {n}");
    let text = format!("{title}.");
    let hours: Vec<Value> = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
        .iter()
        .enumerate()
        .map(|(i, day)| {
            let uid = l.uid(&short, &(i + 1).to_string());
            if *day == "sun" {
                json!({ "_uid": uid, "day": day, "closed": true })
            } else {
                json!({ "_uid": uid, "day": day, "opens": "09:00", "closes": "17:00" })
            }
        })
        .collect();
    json!({
        "title": title,
        "address": { "street": text, "postal_code": format!("100{n} AA"), "city": text },
        "opening_hours": hours,
        "seo": seo(&title),
    })
}
