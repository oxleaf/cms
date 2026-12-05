//! The symbolic names of the UX seed (docs/spec/harness.md 7.4): the one list of every name the
//! seed has, with its UUID (7.1 rule 2).
//!
//! The list holds the parts whose stage loads later too (docs/spec/slices.md 3.2): the six
//! assets, the token and the two redirects have their names before their modules exist. It is
//! what `TestApp::id` knows for an app built from `Fixture::Ux`, what `oxleaf:fixture:ids`
//! prints, what `GET /__oxleaf/test/fixture-ids` answers, and the content of
//! `tests/e2e/fixture-ids.json`.

use std::collections::BTreeMap;

use uuid::Uuid;

use super::{people, seed};
use crate::testing::fixture_id;

/// The six assets of admin-ux.md 4.6 and 4.12.
const ASSETS: [&str; 6] = [
    "asset.heroMountains",
    "asset.teamAda",
    "asset.office",
    "asset.unusedBanner",
    "asset.priceList",
    "asset.oldBanner",
];

/// The two redirects of admin-ux.md 4.4.
const REDIRECTS: [&str; 2] = ["redirect.aboutUs", "redirect.oldContact"];

/// The blocks and list items outside `leaf.longPage` (harness.md 7.4): the five top-level blocks
/// of `leaf.about` and what its Columns block holds, the two blocks of `leaf.services`, the four
/// menu items and the social link.
const UIDS: [&str; 17] = [
    "uid.aboutHero",
    "uid.aboutText",
    "uid.aboutColumns",
    "uid.aboutQuote",
    "uid.aboutCta",
    "uid.aboutColumn1",
    "uid.aboutColumn2",
    "uid.aboutColumn1Text",
    "uid.aboutColumn2Text",
    "uid.aboutColumn2Image",
    "uid.servicesText",
    "uid.servicesQuote",
    "uid.menuItem1",
    "uid.menuItem2",
    "uid.menuItem3",
    "uid.menuItem4",
    "uid.socialGithub",
];

/// The localizations whose revisions admin-ux.md 4.5 lists, with the number of revisions each
/// has in the end; every other localization has the revisions of its first day.
const HISTORY: [(&str, &str, u32); 4] = [
    ("leaf.about", "demo-nl", 3),
    ("leaf.services", "demo-en", 3),
    ("leaf.helloOxleaf", "demo-en", 3),
    ("leaf.spring", "demo-en", 2),
];

/// The blocks of `leaf.longPage` (harness.md 7.4 completion 5): `uid.longPage01` to
/// `uid.longPage60`, and for each Columns block (the fifth of every group of six) its two columns
/// and their Text blocks.
fn long_page_uids() -> Vec<String> {
    let mut names = Vec::new();
    for n in 1..=60_u32 {
        let block = format!("uid.longPage{n:02}");
        if n % 6 == 5 {
            for column in 1..=2 {
                names.push(format!("{block}.col{column}"));
                names.push(format!("{block}.col{column}.text"));
            }
        }
        names.push(block);
    }
    names
}

/// Every revision: `revision.<leaf name without "leaf.">.<site>.<number>`.
fn revisions() -> Vec<String> {
    let mut counts: BTreeMap<(String, String), u32> = BTreeMap::new();
    for (leaf, site, count) in seed::first_day_revisions() {
        counts.insert((leaf, site.to_owned()), count);
    }
    for (leaf, site, count) in HISTORY {
        counts.insert((leaf.to_owned(), site.to_owned()), count);
    }
    counts
        .into_iter()
        .flat_map(|((leaf, site), count)| {
            let short = leaf.strip_prefix("leaf.").unwrap_or(&leaf).to_owned();
            (1..=count).map(move |number| format!("revision.{short}.{site}.{number}"))
        })
        .collect()
}

/// Every symbolic name of the UX seed, sorted: every `leaf.*` (44), the six `asset.*`, the eight
/// `user.*`, `token.contentAgent`, every `uid.*`, the two `redirect.*` and every
/// `revision.<leaf>.<site>.<number>`.
#[must_use]
pub fn fixture_names() -> Vec<String> {
    let mut names: Vec<String> = seed::leaf_names();
    names.extend(ASSETS.iter().map(|name| (*name).to_owned()));
    names.extend(people::USERS.iter().map(|(name, _)| (*name).to_owned()));
    names.extend(people::TOKENS.iter().map(|(name, _, _)| (*name).to_owned()));
    names.extend(UIDS.iter().map(|name| (*name).to_owned()));
    names.extend(long_page_uids());
    names.extend(REDIRECTS.iter().map(|name| (*name).to_owned()));
    names.extend(revisions());
    names.sort();
    names.dedup();
    names
}

/// The id map of the UX seed: every symbolic name with its UUID (harness.md 7.1 rule 2).
#[must_use]
pub fn fixture_ids() -> BTreeMap<String, Uuid> {
    fixture_names()
        .into_iter()
        .map(|name| {
            let id = fixture_id(&name);
            (name, id)
        })
        .collect()
}

/// The id map as `tests/e2e/fixture-ids.json` holds it (harness.md 7.3): a JSON object with
/// sorted keys, two-space indentation and a final newline.
#[must_use]
pub fn fixture_ids_json() -> String {
    let map: BTreeMap<String, String> = fixture_ids()
        .into_iter()
        .map(|(name, id)| (name, id.hyphenated().to_string()))
        .collect();
    let mut text = serde_json::to_string_pretty(&map).expect("a map of strings serializes");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(prefix: &str) -> usize {
        fixture_names()
            .iter()
            .filter(|name| name.starts_with(prefix))
            .count()
    }

    #[test]
    fn the_list_holds_every_kind_of_name_of_harness_7_4() {
        assert_eq!(count("leaf."), 44);
        assert_eq!(count("asset."), 6);
        assert_eq!(count("user."), 8);
        assert_eq!(count("token."), 1);
        assert_eq!(count("redirect."), 2);
        // 17 outside the long page, 60 top-level blocks and 4 per Columns block there.
        assert_eq!(count("uid."), 17 + 60 + 10 * 4);
        let names = fixture_names();
        for name in [
            "leaf.generated01",
            "leaf.generated22",
            "leaf.oldPromo",
            "uid.longPage05.col2.text",
            "uid.longPage59.col1",
            "uid.longPage60",
            "revision.services.demo-en.3",
            "revision.about.demo-nl.3",
            "revision.spring.demo-en.2",
            "revision.oldPromo.demo-en.2",
            "revision.contact.demo-nl.1",
        ] {
            assert!(names.iter().any(|known| known == name), "{name} is missing");
        }
        for name in [
            "revision.contact.demo-en.2",
            "revision.team.demo-nl.1",
            "uid.longPage06.col1",
        ] {
            assert!(!names.iter().any(|known| known == name), "{name} is listed");
        }
    }

    /// Every name the seed writes is in the list with its UUID, and every revision and leaf of
    /// the list is one the seed writes: the list and the seed cannot drift apart.
    #[laravel::test]
    async fn the_list_and_the_names_the_seed_writes_agree() {
        let names = crate::testing::seed::Names::default();
        seed::load(&mut crate::testing::seed::SeedWriter::names_only(&names)).await;
        let written = names
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .names;
        let ids = fixture_ids();

        for (name, id) in &written {
            assert_eq!(ids.get(name), Some(id), "{name} is written but not listed");
        }
        for prefix in ["revision.", "leaf."] {
            let listed: Vec<&String> = ids.keys().filter(|name| name.starts_with(prefix)).collect();
            let seeded: Vec<&String> = written
                .keys()
                .filter(|name| name.starts_with(prefix))
                .collect();
            assert_eq!(listed, seeded, "{prefix}");
        }
    }

    #[test]
    fn the_json_form_has_sorted_keys_two_space_indentation_and_a_final_newline() {
        let text = fixture_ids_json();

        assert!(text.starts_with("{\n  \""), "{}", &text[..20]);
        assert!(text.ends_with("\"\n}\n"));
        let parsed: BTreeMap<String, String> = serde_json::from_str(&text).expect("JSON");
        assert_eq!(parsed.len(), fixture_names().len());
        assert_eq!(
            parsed.get("leaf.about").map(String::as_str),
            Some("350ab8c9-b717-58f4-a47e-aec78bb8e198")
        );
        let keys: Vec<&str> = text
            .lines()
            .filter_map(|line| line.strip_prefix("  \""))
            .filter_map(|line| line.split('"').next())
            .collect();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        assert_eq!(keys, sorted);
    }
}
