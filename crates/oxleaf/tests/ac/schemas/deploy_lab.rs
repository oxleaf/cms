//! The schemas `DeployLab` and `DeployLabFail`, built with [`builder`] and [`builder_fail`] (the
//! registration and the user `uma` of `HarnessMini`), no seed.
//!
//! - `DeployLab` ([`configure`]): `HarnessMini` plus the content migration [`PrefixTitles`].
//! - `DeployLabFail` ([`configure_fail`]): `DeployLab` plus [`FailEvery`], whose ID is later than
//!   that of `PrefixTitles`.

use oxleaf::Oxleaf;
use oxleaf::migrate::{ContentMigration, MigrationError, MigrationPlan, ops};
use oxleaf::testing::{TestApp, TestAppBuilder};
use serde_json::Value;

use super::harness_mini;

/// The prefix [`PrefixTitles`] puts in front of a note's title.
pub const PREFIX: &str = "N: ";

/// "Given the schema `DeployLab`": its registration and the user `uma`.
pub fn builder() -> TestAppBuilder {
    TestApp::builder()
        .configure(configure)
        .user(harness_mini::uma())
}

/// "Given the schema `DeployLabFail`": its registration and the user `uma`.
pub fn builder_fail() -> TestAppBuilder {
    TestApp::builder()
        .configure(configure_fail)
        .user(harness_mini::uma())
}

/// The registration of `DeployLab`.
pub fn configure(ox: &mut Oxleaf) {
    harness_mini::configure(ox);
    ox.migration::<PrefixTitles>();
}

/// The registration of `DeployLabFail`.
pub fn configure_fail(ox: &mut Oxleaf) {
    configure(ox);
    ox.migration::<FailEvery>();
}

/// `content_type("note")`: a `title` that does not start with `"N: "` gets it in front.
#[derive(Default)]
pub struct PrefixTitles;

impl ContentMigration for PrefixTitles {
    const ID: &'static str = "2026_12_01_000000_prefix_note_titles";
    fn up(&self, plan: &mut MigrationPlan) {
        plan.content_type("note", |fields, _| {
            ops::map_field(fields, "title", |title| match title {
                Value::String(text) if !text.starts_with(PREFIX) => {
                    Value::String(format!("{PREFIX}{text}"))
                }
                other => other,
            });
            Ok(())
        });
    }
}

/// `content_type("note")`: `Err` for every document.
#[derive(Default)]
pub struct FailEvery;

impl ContentMigration for FailEvery {
    const ID: &'static str = "2026_12_02_000000_fail_every_note";
    fn up(&self, plan: &mut MigrationPlan) {
        plan.content_type("note", |_, _| {
            Err(MigrationError("every note fails".to_owned()))
        });
    }
}
