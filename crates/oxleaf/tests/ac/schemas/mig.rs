//! The schemas `Mig` and `MigNoIntro`, the user `root` and the content migrations `M1` to `M7`.
//!
//! `Mig` registers `Post` and `Story`; `MigNoIntro` ([`no_intro`]) is `Mig` without the field
//! `intro` on both. Each has the default site group `main` and the role `admin`; `root` holds
//! `admin` on `main`. A test registers the migrations it names next to the schema:
//!
//! ```ignore
//! TestApp::builder().configure(|ox| { mig::configure(ox); ox.migration::<mig::M1>(); })
//! ```
//!
//! `Post` allows `Post` as a child. A tree holds one home leaf, so this is where a test's second
//! leaf goes: under the first one, created by `root` like any other leaf.

use oxleaf::migrate::{ContentMigration, DocVariant, MigrationError, MigrationPlan, ops};
use oxleaf::prelude::*;
use oxleaf::testing::SeedUser;
use serde_json::Value;

#[derive(ContentType)]
#[content_type(children(Post))]
pub struct Post {
    #[field(required, max = 60)]
    #[indexed]
    pub title: String,
    pub summary: String,
    pub intro: String,
    pub blocks: Blocks<MigBlock>,
}

#[derive(ContentType)]
pub struct Story {
    #[field(required, max = 60)]
    #[indexed]
    pub title: String,
    pub summary: String,
    pub intro: String,
    pub blocks: Blocks<MigBlock>,
}

#[derive(Block)]
pub struct Quote {
    pub quote: String,
    pub author: String,
}

#[derive(Block)]
pub struct Cite {
    pub quote: String,
    pub author: String,
}

#[derive(Block)]
pub struct Wrap {
    pub inner: Blocks<MigBlock>,
}

#[derive(BlockSet)]
pub enum MigBlock {
    Quote(Quote),
    Cite(Cite),
    Wrap(Wrap),
}

/// `Mig`: `Post` and `Story`, the site group `main` and the role `admin`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Post>();
    ox.content_type::<Story>();
    super::main_group(ox);
}

/// `MigNoIntro`: `Mig` without the field `intro` on `Post` and `Story`.
pub mod no_intro {
    use oxleaf::prelude::*;

    use super::MigBlock;

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 60)]
        #[indexed]
        pub title: String,
        pub summary: String,
        pub blocks: Blocks<MigBlock>,
    }

    #[derive(ContentType)]
    pub struct Story {
        #[field(required, max = 60)]
        #[indexed]
        pub title: String,
        pub summary: String,
        pub blocks: Blocks<MigBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        ox.content_type::<Post>();
        ox.content_type::<Story>();
        super::super::main_group(ox);
    }
}

/// `root`: `admin` on the group `main`.
pub fn root() -> SeedUser {
    SeedUser {
        name: "Root",
        email: "root@mig.test",
        admin_language: "en",
        assignments: vec![("admin", "main", None)],
    }
}

fn string(value: &str) -> Value {
    Value::String(value.to_owned())
}

/// `content_type("post")`: when `summary` is a non-empty string, `intro` becomes it and `summary`
/// becomes `""`.
#[derive(Default)]
pub struct M1;

impl ContentMigration for M1 {
    const ID: &'static str = "2026_01_01_000000_move_summary";
    fn up(&self, plan: &mut MigrationPlan) {
        plan.content_type("post", |fields, _| {
            if fields
                .get("summary")
                .and_then(Value::as_str)
                .is_some_and(|summary| !summary.is_empty())
            {
                ops::rename_field(fields, "summary", "intro");
                fields.insert("summary".to_owned(), string(""));
            }
            Ok(())
        });
    }
}

/// `block("quote")`: `quote` becomes its uppercase form.
#[derive(Default)]
pub struct M2;

impl ContentMigration for M2 {
    const ID: &'static str = "2026_01_02_000000_shout_quotes";
    fn up(&self, plan: &mut MigrationPlan) {
        plan.block("quote", |fields, _| {
            ops::map_field(fields, "quote", |value| match value {
                Value::String(text) => Value::String(text.to_uppercase()),
                other => other,
            });
            Ok(())
        });
    }
}

/// `content_type("post")`: `Err` for a working draft titled `"FAIL"`; otherwise `intro` becomes
/// `"seen"`.
#[derive(Default)]
pub struct M3;

impl ContentMigration for M3 {
    const ID: &'static str = "2026_01_03_000000_mark_seen";
    fn up(&self, plan: &mut MigrationPlan) {
        plan.content_type("post", |fields, info| {
            if info.variant == DocVariant::WorkingDraft
                && fields.get("title").and_then(Value::as_str) == Some("FAIL")
            {
                return Err(MigrationError("the title is FAIL".to_owned()));
            }
            fields.insert("intro".to_owned(), string("seen"));
            Ok(())
        });
    }
}

/// `rename_block("quote", "cite")`.
#[derive(Default)]
pub struct M4;

impl ContentMigration for M4 {
    const ID: &'static str = "2026_01_04_000000_quote_to_cite";
    fn up(&self, plan: &mut MigrationPlan) {
        plan.rename_block("quote", "cite");
    }
}

/// `rename_content_type("post", "story")`.
#[derive(Default)]
pub struct M5;

impl ContentMigration for M5 {
    const ID: &'static str = "2026_01_05_000000_post_to_story";
    fn up(&self, plan: &mut MigrationPlan) {
        plan.rename_content_type("post", "story");
    }
}

/// `content_type("post")`: `title` becomes `"Migrated "` followed by the old title.
#[derive(Default)]
pub struct M6;

impl ContentMigration for M6 {
    const ID: &'static str = "2026_01_06_000000_prefix_title";
    fn up(&self, plan: &mut MigrationPlan) {
        plan.content_type("post", |fields, _| {
            ops::map_field(fields, "title", |title| {
                Value::String(format!("Migrated {}", title.as_str().unwrap_or_default()))
            });
            Ok(())
        });
    }
}

/// `content_type("post")`: `title` becomes 61 letters `x`.
#[derive(Default)]
pub struct M7;

impl ContentMigration for M7 {
    const ID: &'static str = "2026_01_07_000000_long_title";
    fn up(&self, plan: &mut MigrationPlan) {
        plan.content_type("post", |fields, _| {
            fields.insert("title".to_owned(), string(&"x".repeat(61)));
            Ok(())
        });
    }
}
