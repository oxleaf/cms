//! The `bench-10k` seed: the UX seed plus exactly 10,000 generated leaves in the site group `demo`,
//! on which the benchmark gates are measured.
//!
//! | Kind | Count | Names | Paths on `demo-en` |
//! |---|---|---|---|
//! | Pages | 1,000 | `leaf.bench.root`, `leaf.bench.s{a}`, `leaf.bench.s{a}.t{b}`, `leaf.bench.s{a}.t{b}.p{c}` | `/bench`, `/bench/s{1..9}`, `/bench/s{a}/t{0..9}`, `/bench/s{a}/t{b}/p{0..9}` |
//! | Categories | 20 | `leaf.bench.cat01` to `leaf.bench.cat20` | `/categories/bench-cat-{01..20}` |
//! | Articles | 8,980 | `leaf.bench.article00001` to `leaf.bench.article08980` | `/news/bench-article-{00001..08980}` |
//!
//! `n` is the running number of a generated leaf (1 to 10,000): the pages breadth first, then the
//! categories, then the articles, so article `i` has `n = 1,020 + i`. `i` is the article number.
//!
//! - Article `i` has the category `cat{((i-1) mod 20)+1}` (449 articles each) and `published_at`
//!   2026-11-30T00:00:00Z minus `i-1` minutes.
//! - Every generated leaf is enabled and published on `demo-en`. The categories and the articles
//!   with `i mod 4 = 0` (2,245) are also enabled and published on `demo-nl`, with the same slug and
//!   the title prefixed "NL "; every other field of a Dutch document is the English one, the shared
//!   fields included. The pages exist on `demo-en` only.
//! - Every generated leaf was created at 2026-11-10T09:00:00Z and published at 2026-11-10T09:05:00Z
//!   by `ada` through the CLI (revisions 1 and 2). An article with `i mod 10 = 0` (898) has a third
//!   revision, "updated" by `eddie` through the admin at 2026-11-28T14:00:00Z, that gives the
//!   working draft on `demo-en` a new summary; its status there is `changed`.
//! - Words come from a fixed list of 64 lower-case words: each word is the list's entry at the next
//!   output of SplitMix64, seeded with `n`, modulo 64. One stream per leaf, drawn in this order: a
//!   page's Text (40 words), Text (40), the two column texts (20 each), Quote (12) and Text (40); an
//!   article's summary (20), the five paragraphs of its body (40 each) and then the summary of its
//!   update (20). A category draws none: its description is empty.
//! - Titles: "Bench article {i, five digits}", "Bench category {two digits}", and "Bench page"
//!   followed by the segments of the page's path, each after a space ("Bench page bench s1 t0 p3").
//! - A block's `_uid` is `fixture_id("uid.bench.{n}.{position path}")`, the position path being
//!   the zero-based indexes from the top-level block down, joined by dots (`uid.bench.105.3.1.0` is
//!   the Text in the second column of the fourth block of page 105).
//! - The asset references (`asset.heroMountains`, `asset.teamAda`) are fixture ids, as in the UX
//!   seed; the asset rows arrive with the asset library and change nothing stored here.
//!
//! The writes go through the seed writer in batches of [`BATCH`] calls per transaction, so the
//! stored rows are those of one call per transaction: what the write paths produce.

use serde_json::{Value, json};

use crate::action::Source;
use crate::testing::seed::{By, SeedWriter};

const ADA: By = By::User("user.ada");
const EDDIE: By = By::User("user.eddie");

/// The number of generated pages, categories and articles.
pub(crate) const PAGES: u32 = 1_000;
pub(crate) const CATEGORIES: u32 = 20;
pub(crate) const ARTICLES: u32 = 8_980;

/// The calls that share one transaction.
pub(crate) const BATCH: usize = 250;

const CREATED_AT: &str = "2026-11-10T09:00:00Z";
const PUBLISHED_AT: &str = "2026-11-10T09:05:00Z";
const CHANGED_AT: &str = "2026-11-28T14:00:00Z";

const ENGLISH: &str = "demo-en";
const DUTCH: &str = "demo-nl";

/// The 64 words of the generated texts.
const WORDS: [&str; 64] = [
    "about", "above", "across", "after", "again", "along", "always", "answer", "around", "before",
    "begin", "below", "better", "between", "bring", "build", "carry", "change", "city", "close",
    "color", "common", "could", "country", "cover", "early", "earth", "every", "family", "field",
    "final", "first", "follow", "found", "garden", "group", "happy", "heard", "house", "large",
    "later", "learn", "light", "little", "market", "might", "money", "morning", "mountain",
    "never", "night", "north", "number", "often", "open", "order", "paper", "people", "place",
    "plant", "river", "second", "simple", "window",
];

/// The pseudo-random generator SplitMix64.
pub(crate) struct SplitMix64(u64);

impl SplitMix64 {
    pub(crate) const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next 64-bit output.
    pub(crate) const fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The next word of the list.
    pub(crate) fn word(&mut self) -> &'static str {
        // The remainder is below 64, so it fits any index type.
        WORDS[usize::try_from(self.next() % 64).expect("below 64")]
    }

    /// The next `count` words.
    pub(crate) fn words(&mut self, count: usize) -> Vec<&'static str> {
        (0..count).map(|_| self.word()).collect()
    }
}

/// One generated page: its running number, name, parent, slug and path on `demo-en`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BenchPage {
    pub(crate) n: u32,
    pub(crate) name: String,
    pub(crate) parent: String,
    pub(crate) slug: String,
    pub(crate) path: String,
}

impl BenchPage {
    /// "Bench page" and the segments of the path: "Bench page bench s1 t0 p3".
    pub(crate) fn title(&self) -> String {
        let mut title = "Bench page".to_owned();
        for segment in self.path.split('/').filter(|segment| !segment.is_empty()) {
            title.push(' ');
            title.push_str(segment);
        }
        title
    }
}

/// The 1,000 pages breadth first: the root, the 9 sections, the 90 topics, the 900 pages.
pub(crate) fn pages() -> Vec<BenchPage> {
    let mut levels: Vec<(String, String, String, String)> = Vec::with_capacity(PAGES as usize);
    levels.push((
        "leaf.bench.root".to_owned(),
        "leaf.home".to_owned(),
        "bench".to_owned(),
        "/bench".to_owned(),
    ));
    for a in 1..=9 {
        levels.push((
            format!("leaf.bench.s{a}"),
            "leaf.bench.root".to_owned(),
            format!("s{a}"),
            format!("/bench/s{a}"),
        ));
    }
    for a in 1..=9 {
        for b in 0..=9 {
            levels.push((
                format!("leaf.bench.s{a}.t{b}"),
                format!("leaf.bench.s{a}"),
                format!("t{b}"),
                format!("/bench/s{a}/t{b}"),
            ));
        }
    }
    for a in 1..=9 {
        for b in 0..=9 {
            for c in 0..=9 {
                levels.push((
                    format!("leaf.bench.s{a}.t{b}.p{c}"),
                    format!("leaf.bench.s{a}.t{b}"),
                    format!("p{c}"),
                    format!("/bench/s{a}/t{b}/p{c}"),
                ));
            }
        }
    }
    levels
        .into_iter()
        .zip(1..)
        .map(|((name, parent, slug, path), n)| BenchPage {
            n,
            name,
            parent,
            slug,
            path,
        })
        .collect()
}

/// The name of category `c` (1 to 20): `leaf.bench.cat07`.
pub(crate) fn category_name(c: u32) -> String {
    format!("leaf.bench.cat{c:02}")
}

/// The name of article `i` (1 to 8,980): `leaf.bench.article00001`.
pub(crate) fn article_name(i: u32) -> String {
    format!("leaf.bench.article{i:05}")
}

/// The running number of article `i`.
pub(crate) const fn article_n(i: u32) -> u32 {
    PAGES + CATEGORIES + i
}

/// The category of article `i`: `((i-1) mod 20)+1`.
pub(crate) const fn category_of(i: u32) -> u32 {
    ((i - 1) % CATEGORIES) + 1
}

/// `published_at` of article `i`: 2026-11-30T00:00:00Z minus `i-1` minutes, in the stored form.
/// Article 8,980 is 6 days, 5 hours and 39 minutes earlier, so every value is in November.
pub(crate) fn published_at(i: u32) -> String {
    const MINUTES_PER_DAY: u32 = 24 * 60;
    let back = i - 1;
    // Minutes since 2026-11-01T00:00:00Z of 2026-11-30T00:00:00Z, minus `back`.
    let minutes = 29 * MINUTES_PER_DAY - back;
    let day = minutes / MINUTES_PER_DAY + 1;
    let hour = minutes % MINUTES_PER_DAY / 60;
    let minute = minutes % 60;
    format!("2026-11-{day:02}T{hour:02}:{minute:02}:00Z")
}

/// Whether article `i` is also on `demo-nl`.
pub(crate) const fn article_on_dutch(i: u32) -> bool {
    i.is_multiple_of(4)
}

/// Whether article `i` has the update that changes its summary on `demo-en`.
pub(crate) const fn article_changed(i: u32) -> bool {
    i.is_multiple_of(10)
}

/// The articles `related` names for article `i`: `((i*3) mod 8980)+1` and `((i*5) mod 8980)+1`,
/// once each. For `i` 4,490 and 8,980 the two are the same article, which a multiple relation
/// stores once (a leaf twice is refused).
pub(crate) fn related(i: u32) -> Vec<u32> {
    let first = (i * 3) % ARTICLES + 1;
    let second = (i * 5) % ARTICLES + 1;
    if first == second {
        vec![first]
    } else {
        vec![first, second]
    }
}

/// The article the link in the second paragraph of article `i` points to: `((i*7) mod 8980)+1`.
pub(crate) const fn linked(i: u32) -> u32 {
    (i * 7) % ARTICLES + 1
}

/// The title of a document on a site: the Dutch documents carry the prefix "NL ".
fn on_site(title: String, site: &str) -> String {
    if site == DUTCH {
        format!("NL {title}")
    } else {
        title
    }
}

/// A rich text value of one paragraph per text.
fn rich(paragraphs: Vec<Value>) -> Value {
    json!({ "type": "doc", "content": paragraphs })
}

/// A paragraph of plain words.
fn paragraph(words: &[&str]) -> Value {
    json!({ "type": "paragraph", "content": [ { "type": "text", "text": words.join(" ") } ] })
}

/// The second paragraph of an article's body: words 3 to 5 carry a link mark to article `target`,
/// words 8 and 9 are bold.
fn marked_paragraph(words: &[&str], target: u32) -> Value {
    let text = |from: usize, to: usize| words[from..to].join(" ");
    json!({ "type": "paragraph", "content": [
        { "type": "text", "text": format!("{} ", text(0, 2)) },
        { "type": "text", "text": text(2, 5), "marks": [
            { "type": "link", "attrs": { "type": "page", "leaf": format!("@id:{}", article_name(target)) } }
        ] },
        { "type": "text", "text": format!(" {} ", text(5, 7)) },
        { "type": "text", "text": text(7, 9), "marks": [ { "type": "bold" } ] },
        { "type": "text", "text": format!(" {}", text(9, words.len())) },
    ] })
}

/// The title of article `i` on `demo-en`.
pub(crate) fn article_title(i: u32) -> String {
    format!("Bench article {i:05}")
}

/// The fields of article `i` on a site, as the seed writes them.
pub(crate) fn article_fields(i: u32, site: &str) -> Value {
    let mut words = SplitMix64::new(u64::from(article_n(i)));
    let summary = words.words(20).join(" ");
    let mut body = Vec::with_capacity(5);
    for number in 1..=5 {
        let paragraph_words = words.words(40);
        body.push(if number == 2 {
            marked_paragraph(&paragraph_words, linked(i))
        } else {
            paragraph(&paragraph_words)
        });
    }
    let title = on_site(article_title(i), site);
    json!({
        "title": title,
        "summary": summary,
        "published_at": published_at(i),
        "category": format!("@id:{}", category_name(category_of(i))),
        "format": "standard",
        "tags": if i.is_multiple_of(2) { json!(["news"]) } else { json!([]) },
        "featured": i.is_multiple_of(100),
        "reading_time": i % 12 + 1,
        "hero_image": if i.is_multiple_of(3) { json!("@id:asset.heroMountains") } else { Value::Null },
        "body": rich(body),
        "related": related(i)
            .into_iter()
            .map(|other| format!("@id:{}", article_name(other)))
            .collect::<Vec<_>>(),
        "seo": { "meta_title": title },
    })
}

/// The summary the update of article `i` writes: the 20 words after the body in the article's
/// stream.
pub(crate) fn changed_summary(i: u32) -> String {
    let mut words = SplitMix64::new(u64::from(article_n(i)));
    // The summary and the five paragraphs come first.
    let _ = words.words(20 + 5 * 40);
    words.words(20).join(" ")
}

/// The fields of category `c` on a site: its title; the description stays empty.
pub(crate) fn category_fields(c: u32, site: &str) -> Value {
    json!({ "title": on_site(format!("Bench category {c:02}"), site) })
}

/// The `_uid` reference of the block at `position` of page `n`.
fn uid(n: u32, position: &str) -> String {
    format!("@id:uid.bench.{n}.{position}")
}

/// A Text block of `words`.
fn text_block(n: u32, position: &str, words: &[&str]) -> Value {
    json!({ "_uid": uid(n, position), "_type": "text", "body": rich(vec![paragraph(words)]) })
}

/// The fields of a page: its title and its eight blocks.
pub(crate) fn page_fields(page: &BenchPage) -> Value {
    let n = page.n;
    let mut words = SplitMix64::new(u64::from(n));
    let title = page.title();
    // The root links to the home page, every other page to its parent.
    let cta_target = if page.name == "leaf.bench.root" {
        "leaf.home"
    } else {
        page.parent.as_str()
    };
    let first = words.words(40);
    let second = words.words(40);
    let left = words.words(20);
    let right = words.words(20);
    let quote = words.words(12).join(" ");
    let last = words.words(40);
    let column = |index: u32, column_words: &[&str]| {
        json!({
            "_uid": uid(n, &format!("3.{index}")),
            "_type": "column",
            "content": [ text_block(n, &format!("3.{index}.0"), column_words) ],
        })
    };
    json!({
        "title": title,
        "blocks": [
            {
                "_uid": uid(n, "0"), "_type": "hero",
                "heading": title,
                "image": "@id:asset.heroMountains",
            },
            text_block(n, "1", &first),
            text_block(n, "2", &second),
            {
                "_uid": uid(n, "3"), "_type": "columns",
                "columns": [ column(0, &left), column(1, &right) ],
            },
            { "_uid": uid(n, "4"), "_type": "quote", "quote": quote },
            text_block(n, "5", &last),
            { "_uid": uid(n, "6"), "_type": "image", "image": "@id:asset.teamAda" },
            {
                "_uid": uid(n, "7"), "_type": "cta",
                "label": "Read more",
                "link": { "type": "page", "leaf": format!("@id:{cta_target}"), "text": null },
            },
        ],
    })
}

/// One generated leaf, in the order of `n`.
enum Generated {
    Page(BenchPage),
    Category(u32),
    Article(u32),
}

impl Generated {
    fn name(&self) -> String {
        match self {
            Generated::Page(page) => page.name.clone(),
            Generated::Category(c) => category_name(*c),
            Generated::Article(i) => article_name(*i),
        }
    }

    const fn content_type(&self) -> &'static str {
        match self {
            Generated::Page(_) => "page",
            Generated::Category(_) => "category",
            Generated::Article(_) => "article",
        }
    }

    fn parent(&self) -> &str {
        match self {
            Generated::Page(page) => &page.parent,
            Generated::Category(_) => "leaf.categories",
            Generated::Article(_) => "leaf.news",
        }
    }

    fn slug(&self) -> String {
        match self {
            Generated::Page(page) => page.slug.clone(),
            Generated::Category(c) => format!("bench-cat-{c:02}"),
            Generated::Article(i) => format!("bench-article-{i:05}"),
        }
    }

    /// Whether the leaf is also on `demo-nl`.
    const fn on_dutch(&self) -> bool {
        match self {
            Generated::Page(_) => false,
            Generated::Category(_) => true,
            Generated::Article(i) => article_on_dutch(*i),
        }
    }

    /// The sites of the leaf, `demo-en` first.
    fn sites(&self) -> &'static [&'static str] {
        if self.on_dutch() {
            &[ENGLISH, DUTCH]
        } else {
            &[ENGLISH]
        }
    }

    fn fields(&self, site: &str) -> Value {
        match self {
            Generated::Page(page) => page_fields(page),
            Generated::Category(c) => category_fields(*c, site),
            Generated::Article(i) => article_fields(*i, site),
        }
    }
}

/// The 10,000 generated leaves in the order of `n`.
fn generated() -> Vec<Generated> {
    let mut leaves: Vec<Generated> = pages().into_iter().map(Generated::Page).collect();
    leaves.extend((1..=CATEGORIES).map(Generated::Category));
    leaves.extend((1..=ARTICLES).map(Generated::Article));
    leaves
}

/// Writes the 10,000 generated leaves after the UX seed: created, then published, then the
/// updates; the clock ends at `FIXTURE_NOW`.
pub(crate) async fn load(seed: &mut SeedWriter<'_>) {
    let leaves = generated();

    seed.source(Source::Cli).at(CREATED_AT);
    for chunk in leaves.chunks(BATCH) {
        seed.begin_batch();
        for leaf in chunk {
            let name = leaf.name();
            let slug = leaf.slug();
            seed.leaf(
                &name,
                leaf.content_type(),
                Some(leaf.parent()),
                ENGLISH,
                &slug,
                leaf.fields(ENGLISH),
                ADA,
            )
            .await;
            if leaf.on_dutch() {
                seed.localize(&name, DUTCH, &slug, leaf.fields(DUTCH), ADA)
                    .await;
            }
        }
        seed.commit_batch().await;
    }

    // Breadth first, so every parent is live before its children.
    seed.at(PUBLISHED_AT);
    for chunk in leaves.chunks(BATCH) {
        seed.begin_batch();
        for leaf in chunk {
            let name = leaf.name();
            for site in leaf.sites() {
                seed.publish(&name, site, ADA).await;
            }
        }
        seed.commit_batch().await;
    }

    seed.source(Source::Admin).at(CHANGED_AT);
    let changed: Vec<u32> = (1..=ARTICLES).filter(|i| article_changed(*i)).collect();
    for chunk in changed.chunks(BATCH) {
        seed.begin_batch();
        for i in chunk {
            seed.save(
                &article_name(*i),
                ENGLISH,
                json!({ "summary": changed_summary(*i) }),
                EDDIE,
            )
            .await;
        }
        seed.commit_batch().await;
    }

    seed.at(crate::clock::FIXTURE_NOW);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix64_gives_the_reference_outputs_and_the_same_words_on_every_call() {
        let mut generator = SplitMix64::new(1_234_567);
        let outputs: Vec<u64> = (0..5).map(|_| generator.next()).collect();
        assert_eq!(
            outputs,
            [
                6_457_827_717_110_365_317,
                3_203_168_211_198_807_973,
                9_817_491_932_198_370_423,
                4_593_380_528_125_082_431,
                16_408_922_859_458_223_821,
            ]
        );

        let first = SplitMix64::new(1_021).words(40);
        assert_eq!(first, SplitMix64::new(1_021).words(40));
        assert_ne!(first, SplitMix64::new(1_022).words(40));
        assert_eq!(article_fields(1, ENGLISH), article_fields(1, ENGLISH));
        assert_eq!(
            WORDS
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            64
        );
        assert!(
            WORDS
                .iter()
                .all(|word| word.chars().all(|c| c.is_ascii_lowercase()))
        );
    }

    #[test]
    fn the_seed_has_1000_pages_20_categories_and_8980_articles() {
        let leaves = generated();
        let count = |kind: &str| {
            leaves
                .iter()
                .filter(|leaf| leaf.content_type() == kind)
                .count()
        };

        assert_eq!(leaves.len(), 10_000);
        assert_eq!(count("page"), 1_000);
        assert_eq!(count("category"), 20);
        assert_eq!(count("article"), 8_980);
        let names: std::collections::BTreeSet<String> =
            leaves.iter().map(Generated::name).collect();
        assert_eq!(names.len(), 10_000);
        // `n` runs over the pages, then the categories, then the articles.
        assert_eq!(pages().last().map(|page| page.n), Some(1_000));
        assert_eq!(article_n(1), 1_021);
        assert_eq!(article_n(8_980), 10_000);
    }

    #[test]
    fn the_pages_are_numbered_breadth_first_with_their_names_and_paths() {
        let pages = pages();
        let page = |n: u32| &pages[n as usize - 1];

        assert_eq!(
            *page(1),
            BenchPage {
                n: 1,
                name: "leaf.bench.root".to_owned(),
                parent: "leaf.home".to_owned(),
                slug: "bench".to_owned(),
                path: "/bench".to_owned(),
            }
        );
        assert_eq!(page(2).name, "leaf.bench.s1");
        assert_eq!(page(10).path, "/bench/s9");
        assert_eq!(page(11).name, "leaf.bench.s1.t0");
        assert_eq!(page(11).parent, "leaf.bench.s1");
        assert_eq!(page(100).path, "/bench/s9/t9");
        assert_eq!(page(101).name, "leaf.bench.s1.t0.p0");
        assert_eq!(page(101).parent, "leaf.bench.s1.t0");
        assert_eq!(page(104).path, "/bench/s1/t0/p3");
        assert_eq!(page(104).title(), "Bench page bench s1 t0 p3");
        assert_eq!(page(1).title(), "Bench page bench");
        assert_eq!(page(1_000).path, "/bench/s9/t9/p9");
        // 1 root, 9 sections, 90 topics and 900 pages: four levels.
        let depth = |page: &BenchPage| page.path.matches('/').count();
        for (level, expected) in [(1, 1), (2, 9), (3, 90), (4, 900)] {
            assert_eq!(
                pages.iter().filter(|page| depth(page) == level).count(),
                expected
            );
        }
        assert_eq!(
            pages
                .iter()
                .filter(|page| page.parent == "leaf.bench.root")
                .count(),
            9
        );
    }

    #[test]
    fn categories_and_articles_have_their_names_slugs_and_parents() {
        let category = Generated::Category(7);
        assert_eq!(category.name(), "leaf.bench.cat07");
        assert_eq!(category.slug(), "bench-cat-07");
        assert_eq!(category.parent(), "leaf.categories");
        assert_eq!(category.sites(), [ENGLISH, DUTCH]);
        assert_eq!(
            category_fields(7, ENGLISH),
            json!({ "title": "Bench category 07" })
        );
        assert_eq!(
            category_fields(7, DUTCH),
            json!({ "title": "NL Bench category 07" })
        );

        let article = Generated::Article(42);
        assert_eq!(article.name(), "leaf.bench.article00042");
        assert_eq!(article.slug(), "bench-article-00042");
        assert_eq!(article.parent(), "leaf.news");
        assert_eq!(Generated::Article(8_980).name(), "leaf.bench.article08980");
        assert_eq!(Generated::Page(pages().remove(0)).sites(), [ENGLISH]);
    }

    #[test]
    fn every_category_has_449_articles() {
        assert_eq!(category_of(1), 1);
        assert_eq!(category_of(20), 20);
        assert_eq!(category_of(21), 1);
        assert_eq!(category_of(8_980), 20);
        for c in 1..=CATEGORIES {
            assert_eq!(
                (1..=ARTICLES).filter(|i| category_of(*i) == c).count(),
                449,
                "cat{c:02}"
            );
        }
        assert_eq!(
            article_fields(147, ENGLISH)["category"],
            json!("@id:leaf.bench.cat07")
        );
    }

    #[test]
    fn published_at_runs_back_one_minute_per_article() {
        assert_eq!(published_at(1), "2026-11-30T00:00:00Z");
        assert_eq!(published_at(2), "2026-11-29T23:59:00Z");
        assert_eq!(published_at(1_441), "2026-11-29T00:00:00Z");
        assert_eq!(published_at(8_980), "2026-11-23T18:21:00Z");
        let all: std::collections::BTreeSet<String> = (1..=ARTICLES).map(published_at).collect();
        assert_eq!(all.len(), 8_980);
    }

    #[test]
    fn a_quarter_of_the_articles_are_on_demo_nl_and_898_are_changed() {
        assert_eq!(
            (1..=ARTICLES).filter(|i| article_on_dutch(*i)).count(),
            2_245
        );
        assert_eq!((1..=ARTICLES).filter(|i| article_changed(*i)).count(), 898);
        assert_eq!(Generated::Article(4).sites(), [ENGLISH, DUTCH]);
        assert_eq!(Generated::Article(5).sites(), [ENGLISH]);
        assert_ne!(changed_summary(10), article_fields(10, ENGLISH)["summary"]);
        assert_eq!(changed_summary(10).split(' ').count(), 20);
    }

    #[test]
    fn an_article_has_the_fields_of_its_number() {
        let fields = article_fields(300, ENGLISH);

        assert_eq!(fields["title"], "Bench article 00300");
        assert_eq!(fields["seo"]["meta_title"], "Bench article 00300");
        assert_eq!(
            fields["summary"]
                .as_str()
                .map(|text| text.split(' ').count()),
            Some(20)
        );
        assert_eq!(fields["published_at"], published_at(300));
        assert_eq!(fields["format"], "standard");
        assert_eq!(fields["tags"], json!(["news"]));
        assert_eq!(fields["featured"], true);
        // (300 mod 12) + 1.
        assert_eq!(fields["reading_time"], 1);
        assert_eq!(fields["hero_image"], "@id:asset.heroMountains");
        assert_eq!(
            fields["related"],
            json!(["@id:leaf.bench.article00901", "@id:leaf.bench.article01501"])
        );

        let odd = article_fields(301, ENGLISH);
        assert_eq!(odd["tags"], json!([]));
        assert_eq!(odd["featured"], false);
        assert_eq!(odd["hero_image"], Value::Null);
        // The two related articles coincide for 4,490 and 8,980 and are stored once.
        assert_eq!(related(4_490), [4_491]);
        assert_eq!(related(8_980), [1]);

        // Five paragraphs of 40 words; in the second, words 3 to 5 link to article
        // ((i*7) mod 8980)+1 and words 8 and 9 are bold.
        let body = fields["body"]["content"].as_array().expect("paragraphs");
        assert_eq!(body.len(), 5);
        let words_of = |paragraph: &Value| -> usize {
            paragraph["content"]
                .as_array()
                .expect("text nodes")
                .iter()
                .map(|node| node["text"].as_str().expect("text"))
                .collect::<String>()
                .split(' ')
                .count()
        };
        assert!(body.iter().all(|paragraph| words_of(paragraph) == 40));
        let second = body[1]["content"].as_array().expect("text nodes");
        assert_eq!(
            second[1]["text"].as_str().map(|t| t.split(' ').count()),
            Some(3)
        );
        assert_eq!(
            second[1]["marks"],
            json!([{ "type": "link", "attrs": { "type": "page", "leaf": "@id:leaf.bench.article02101" } }])
        );
        assert_eq!(second[3]["marks"], json!([{ "type": "bold" }]));
        assert_eq!(
            second[3]["text"].as_str().map(|t| t.split(' ').count()),
            Some(2)
        );

        // The Dutch document differs in its title only.
        let mut dutch = article_fields(300, DUTCH);
        assert_eq!(dutch["title"], "NL Bench article 00300");
        assert_eq!(dutch["seo"]["meta_title"], "NL Bench article 00300");
        dutch["title"] = fields["title"].clone();
        dutch["seo"] = fields["seo"].clone();
        assert_eq!(dutch, fields);
    }

    #[test]
    fn a_page_has_eight_blocks_with_their_identifiers() {
        let pages = pages();
        let fields = page_fields(&pages[104]);
        let blocks = fields["blocks"].as_array().expect("blocks");

        assert_eq!(fields["title"], "Bench page bench s1 t0 p4");
        let types: Vec<&str> = blocks
            .iter()
            .map(|block| block["_type"].as_str().expect("a type"))
            .collect();
        assert_eq!(
            types,
            [
                "hero", "text", "text", "columns", "quote", "text", "image", "cta"
            ]
        );
        assert_eq!(blocks[0]["_uid"], "@id:uid.bench.105.0");
        assert_eq!(blocks[0]["heading"], "Bench page bench s1 t0 p4");
        assert_eq!(blocks[0]["image"], "@id:asset.heroMountains");
        assert_eq!(blocks[3]["columns"][1]["_uid"], "@id:uid.bench.105.3.1");
        assert_eq!(
            blocks[3]["columns"][1]["content"][0]["_uid"],
            "@id:uid.bench.105.3.1.0"
        );
        assert_eq!(
            blocks[4]["quote"]
                .as_str()
                .map(|quote| quote.split(' ').count()),
            Some(12)
        );
        assert_eq!(blocks[6]["image"], "@id:asset.teamAda");
        assert_eq!(blocks[7]["label"], "Read more");
        assert_eq!(blocks[7]["link"]["leaf"], "@id:leaf.bench.s1.t0");
        assert_eq!(blocks[7]["_uid"], "@id:uid.bench.105.7");
        // The root links to the home page.
        assert_eq!(
            page_fields(&pages[0])["blocks"][7]["link"]["leaf"],
            "@id:leaf.home"
        );
    }

    /// The seed run through a writer that writes nothing knows every name it writes, each with its
    /// fixture id: the leaves, their revisions and the blocks of the pages.
    #[laravel::test]
    async fn the_seed_names_every_leaf_revision_and_block_by_its_fixture_id() {
        let names = crate::testing::seed::Names::default();
        load(&mut SeedWriter::names_only(&names)).await;
        let known = names
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .names;
        let count = |prefix: &str| known.keys().filter(|name| name.starts_with(prefix)).count();

        assert_eq!(count("leaf.bench."), 10_000);
        // Eight top-level blocks, two columns and their two texts per page.
        assert_eq!(count("uid.bench."), 12_000);
        // Two revisions per localization (10,000 English, 2,265 Dutch) and 898 updates.
        assert_eq!(count("revision.bench."), 2 * 10_000 + 2 * 2_265 + 898);
        for name in [
            "uid.bench.105.3.1.0",
            "leaf.bench.s9.t9.p9",
            "revision.bench.article00010.demo-en.3",
            "revision.bench.article00004.demo-nl.2",
            "revision.bench.cat20.demo-nl.2",
            "asset.teamAda",
        ] {
            assert_eq!(
                known.get(name),
                Some(&crate::testing::fixture_id(name)),
                "{name}"
            );
        }
        for name in [
            "revision.bench.article00011.demo-en.3",
            "revision.bench.article00010.demo-nl.1",
            "revision.bench.root.demo-nl.1",
        ] {
            assert!(!known.contains_key(name), "{name}");
        }
    }
}
