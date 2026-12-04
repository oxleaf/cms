//! The documents of the UX fixture's leaves (docs/spec/admin-ux.md 4.4 and 4.12, with the
//! completions of docs/spec/harness.md 7.4), as the fields a seed call takes: JSON by field
//! handle, `"@id:<name>"` for the identifiers of other names. A field that is not given gets
//! its default when the seed writer applies the fields.
//!
//! Values that admin-ux.md leaves open and that no completion fixes (the Dutch texts of
//! `leaf.about` other than the Hero heading and the draft's quote) are chosen here once.

use serde_json::{Value, json};

/// A rich text value of one paragraph holding `text` (completion 6).
pub(super) fn rich(text: &str) -> Value {
    json!({
        "type": "doc",
        "content": [ { "type": "paragraph", "content": [ { "type": "text", "text": text } ] } ]
    })
}

/// An internal link to a leaf, without a link text.
fn page_link(leaf: &str) -> Value {
    json!({ "type": "page", "leaf": format!("@id:{leaf}"), "text": null })
}

/// A page without blocks (completion 3): only its title.
pub(super) fn page(title: &str) -> Value {
    json!({ "title": title })
}

/// A category: its title; the description stays empty.
pub(super) fn category(title: &str) -> Value {
    json!({ "title": title })
}

/// `leaf.about`: the five top-level blocks of admin-ux.md 4.4 with the same `_uid`s on both
/// sites. On `demo-nl` the working draft differs from the live version only in the quote
/// (`dutch_draft`).
pub(super) fn about(site: &str, dutch_draft: bool) -> Value {
    let english = site == "demo-en";
    let text = |en: &str, nl: &str| {
        if english {
            en.to_owned()
        } else {
            nl.to_owned()
        }
    };
    let quote = if english {
        "Fast to run, fast to ship."
    } else if dutch_draft {
        "Snel in gebruik, snel live."
    } else {
        "Snel te draaien, snel te leveren."
    };
    json!({
        "title": text("About us", "Over ons"),
        "blocks": [
            {
                "_uid": "@id:uid.aboutHero", "_type": "hero",
                "heading": text("About Oxleaf", "Over Oxleaf"),
                "subheading": text("A fast CMS for agencies", "Een snel CMS voor bureaus"),
                "image": "@id:asset.heroMountains"
            },
            {
                "_uid": "@id:uid.aboutText", "_type": "text",
                "body": rich(&text(
                    "We are a small team building a fast CMS.",
                    "Wij zijn een klein team dat een snel CMS bouwt."
                ))
            },
            {
                "_uid": "@id:uid.aboutColumns", "_type": "columns",
                "columns": [
                    {
                        "_uid": "@id:uid.aboutColumn1", "_type": "column",
                        "content": [ {
                            "_uid": "@id:uid.aboutColumn1Text", "_type": "text",
                            "body": rich(&text("Column one", "Kolom één"))
                        } ]
                    },
                    {
                        "_uid": "@id:uid.aboutColumn2", "_type": "column",
                        "content": [
                            {
                                "_uid": "@id:uid.aboutColumn2Text", "_type": "text",
                                "body": rich(&text("Column two", "Kolom twee"))
                            },
                            {
                                "_uid": "@id:uid.aboutColumn2Image", "_type": "image",
                                "image": "@id:asset.teamAda"
                            }
                        ]
                    }
                ]
            },
            { "_uid": "@id:uid.aboutQuote", "_type": "quote", "quote": quote, "author": "Ada" },
            {
                "_uid": "@id:uid.aboutCta", "_type": "cta",
                "label": text("Contact us", "Neem contact op"),
                "link": page_link("leaf.contact")
            }
        ]
    })
}

/// The Text block of `leaf.services` (completion 4).
fn services_text(body: &str) -> Value {
    json!({ "_uid": "@id:uid.servicesText", "_type": "text", "body": rich(body) })
}

/// `leaf.services` on `demo-en` as created and published: one Text block "We build websites."
pub(super) fn services_en() -> Value {
    json!({ "title": "Services", "blocks": [ services_text("We build websites.") ] })
}

/// The blocks of the working draft of `leaf.services` (`demo-en`) after `eddie`'s save: the
/// intro "We design and build websites." and a Quote block "Quality first."
pub(super) fn services_en_update() -> Value {
    json!({
        "blocks": [
            services_text("We design and build websites."),
            { "_uid": "@id:uid.servicesQuote", "_type": "quote", "quote": "Quality first." }
        ]
    })
}

/// `leaf.services` on `demo-nl`: one Text block "Wij bouwen websites."
pub(super) fn services_nl() -> Value {
    json!({ "title": "Diensten", "blocks": [ services_text("Wij bouwen websites.") ] })
}

/// `leaf.longPage` (completion 5): ten groups of six blocks; in group `k`, four Text blocks
/// "Paragraph {4k-3}" to "Paragraph {4k}", a Columns block whose two columns hold one Text block
/// each ("Column {k} left", "Column {k} right") and an Image block with `asset.heroMountains`.
/// The top-level blocks are `uid.longPage01` to `uid.longPage60` in order.
pub(super) fn long_page() -> Value {
    let mut blocks = Vec::with_capacity(60);
    for k in 1..=10_u32 {
        let first = 6 * (k - 1);
        for i in 1..=4 {
            blocks.push(json!({
                "_uid": format!("@id:uid.longPage{:02}", first + i),
                "_type": "text",
                "body": rich(&format!("Paragraph {:02}", 4 * k - 4 + i)),
            }));
        }
        let columns = format!("uid.longPage{:02}", first + 5);
        let column = |side: &str, n: u8| {
            json!({
                "_uid": format!("@id:{columns}.col{n}"),
                "_type": "column",
                "content": [ {
                    "_uid": format!("@id:{columns}.col{n}.text"),
                    "_type": "text",
                    "body": rich(&format!("Column {k:02} {side}")),
                } ],
            })
        };
        blocks.push(json!({
            "_uid": format!("@id:{columns}"),
            "_type": "columns",
            "columns": [ column("left", 1), column("right", 2) ],
        }));
        blocks.push(json!({
            "_uid": format!("@id:uid.longPage{:02}", first + 6),
            "_type": "image",
            "image": "@id:asset.heroMountains",
        }));
    }
    json!({ "title": "Long page", "blocks": blocks })
}

/// `leaf.helloOxleaf` on `demo-en` as created and published, with the summary of the live
/// version; the content agent's save changes the summary (admin-ux.md 4.5).
pub(super) fn hello_en() -> Value {
    json!({
        "title": "Hello Oxleaf",
        "summary": "Our first article.",
        "published_at": "2026-11-21T08:30:00Z",
        "category": "@id:leaf.catProduct",
        "format": "standard",
        "tags": ["news"],
        "featured": true,
        "reading_time": 3,
        "author_email": "ada@oxleaf.test",
        "hero_image": "@id:asset.heroMountains",
        "body": rich("Welcome to Oxleaf."),
        "related": ["@id:leaf.winterSale"],
        "seo": { "meta_title": "Hello Oxleaf" }
    })
}

/// The content agent's change to the working draft of `leaf.helloOxleaf` (`demo-en`).
pub(super) fn hello_en_update() -> Value {
    json!({ "summary": "Updated by the content agent." })
}

/// `leaf.helloOxleaf` on `demo-nl`: its own texts, and the shared fields of `demo-en`.
pub(super) fn hello_nl() -> Value {
    json!({
        "title": "Hallo Oxleaf",
        "summary": "Ons eerste artikel.",
        "published_at": "2026-11-21T08:30:00Z",
        "category": "@id:leaf.catProduct",
        "featured": true,
        "hero_image": "@id:asset.heroMountains",
        "body": rich("Welkom bij Oxleaf."),
        "related": ["@id:leaf.winterSale"],
        "seo": { "meta_title": "Hallo Oxleaf" }
    })
}

/// `leaf.releaseNotes` (`demo-en`): no category, so it cannot be published.
pub(super) fn release_notes() -> Value {
    json!({
        "title": "Release notes 0.1",
        "published_at": "2026-12-05T09:00:00Z",
        "category": null
    })
}

/// `leaf.winterSale` on `demo-en` and, with its Dutch title and summary (completion 7), on
/// `demo-nl`.
pub(super) fn winter_sale(site: &str) -> Value {
    let (title, summary) = if site == "demo-en" {
        ("Winter sale", "Big discounts this winter.")
    } else {
        ("Winteractie", "Grote kortingen deze winter.")
    };
    json!({
        "title": title,
        "summary": summary,
        "published_at": "2026-11-01T12:00:00Z",
        "category": "@id:leaf.catProduct"
    })
}

/// `leaf.generatedNN` (`demo-en`): published at 2026-11-20T09:00:00Z for 01 and one day earlier
/// for each next number; category `leaf.catEngineering`.
pub(super) fn generated(n: u32) -> Value {
    let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 20).expect("a date")
        - chrono::Days::new(u64::from(n - 1));
    json!({
        "title": format!("Generated article {n:02}"),
        "published_at": format!("{day}T09:00:00Z"),
        "category": "@id:leaf.catEngineering"
    })
}

/// `leaf.oldPromo` (`demo-en`, admin-ux.md 4.12).
pub(super) fn old_promo() -> Value {
    json!({
        "title": "Old promo",
        "summary": "Last year's promotion.",
        "published_at": "2026-11-10T09:00:00Z",
        "category": "@id:leaf.catCommunity",
        "format": "standard",
        "hero_image": "@id:asset.oldBanner"
    })
}

/// `leaf.mainMenu`: four items with the same `_uid`s and links on both sites (completion 8).
pub(super) fn main_menu(site: &str) -> Value {
    let english = site == "demo-en";
    let labels = if english {
        ["Home", "About us", "News", "Contact"]
    } else {
        ["Home", "Over ons", "Nieuws", "Contact"]
    };
    let targets = ["leaf.home", "leaf.about", "leaf.news", "leaf.contact"];
    let items: Vec<Value> = labels
        .iter()
        .zip(targets)
        .enumerate()
        .map(|(i, (label, target))| {
            json!({
                "_uid": format!("@id:uid.menuItem{}", i + 1),
                "label": label,
                "link": page_link(target),
            })
        })
        .collect();
    json!({
        "title": if english { "Main menu" } else { "Hoofdmenu" },
        "items": items
    })
}

/// `leaf.settings`: the site name, the shared contact email and one social link, the same on
/// both sites (completion 8).
pub(super) fn settings(site: &str) -> Value {
    json!({
        "title": if site == "demo-en" { "Settings" } else { "Instellingen" },
        "site_name": "Oxleaf Demo",
        "contact_email": "hello@oxleaf.test",
        "social_links": [ {
            "_uid": "@id:uid.socialGithub",
            "network": "github",
            "link": { "type": "url", "url": "https://github.com/oxleaf", "new_tab": false, "text": null }
        } ]
    })
}

/// `leaf.bSettings`: the site name "Brand B", no contact email, no social links.
pub(super) fn brand_b_settings() -> Value {
    json!({ "title": "Settings", "site_name": "Brand B" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_long_page_has_sixty_blocks_in_groups_of_six() {
        let page = long_page();
        let blocks = page["blocks"].as_array().expect("blocks");

        assert_eq!(blocks.len(), 60);
        assert_eq!(blocks[0]["_uid"], "@id:uid.longPage01");
        assert_eq!(
            blocks[0]["body"]["content"][0]["content"][0]["text"],
            "Paragraph 01"
        );
        assert_eq!(blocks[4]["_type"], "columns");
        assert_eq!(blocks[4]["columns"][1]["_uid"], "@id:uid.longPage05.col2");
        assert_eq!(
            blocks[4]["columns"][1]["content"][0]["body"]["content"][0]["content"][0]["text"],
            "Column 01 right"
        );
        assert_eq!(blocks[5]["_type"], "image");
        assert_eq!(
            blocks[57]["body"]["content"][0]["content"][0]["text"],
            "Paragraph 40"
        );
        assert_eq!(blocks[59]["_uid"], "@id:uid.longPage60");
    }

    #[test]
    fn generated_articles_are_published_one_day_apart() {
        assert_eq!(generated(1)["published_at"], "2026-11-20T09:00:00Z");
        assert_eq!(generated(22)["published_at"], "2026-10-30T09:00:00Z");
        assert_eq!(generated(7)["title"], "Generated article 07");
    }
}
