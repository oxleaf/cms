//! The migration trait, the plan a migration declares, and how a plan transforms one document.

use std::fmt;

use serde_json::Value;

use crate::id::LeafId;
use crate::schema::Fields;

/// A content migration: Rust code that rewrites stored documents after a breaking schema change.
///
/// A migration works on stored documents as raw JSON, not on typed values: the old shape no longer
/// has a Rust type. It sees keys the current description does not know and may write such keys.
/// Register it in `configure` with [`Oxleaf::migration`](crate::Oxleaf::migration); it runs once
/// per database, in ascending order of its [`ID`](ContentMigration::ID).
///
/// A closure of the plan is deterministic and reads neither the clock, the database nor the
/// network: everything it needs is the document it is given. It returns `Err` to stop the
/// migration, which then changes nothing.
pub trait ContentMigration: Default + Send + Sync + 'static {
    /// `YYYY_MM_DD_HHMMSS_snake_case_name`. Unique. Migrations run in ascending order of this string.
    const ID: &'static str;
    /// The change keys of `oxleaf:schema:diff` that this migration handles. A trailing `*` matches
    /// any rest.
    const COVERS: &'static [&'static str] = &[];
    /// Declares the transformations. Called once per run; it MUST only call methods of the plan.
    fn up(&self, plan: &mut MigrationPlan);
}

/// Which stored copy of a leaf's document on a site a closure sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocVariant {
    /// The working draft: the copy that saves write to.
    WorkingDraft,
    /// The live version: the copy the site publishes.
    LiveVersion,
    /// The scheduled snapshot: the copy a scheduled publish makes live.
    ScheduledSnapshot,
    /// A revision, by its number.
    Revision(u32),
}

/// Where the document a closure transforms is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocInfo<'a> {
    /// The leaf the document belongs to.
    pub leaf: LeafId,
    /// The handle of the site the copy is stored for.
    pub site: &'a str,
    /// The leaf's content type after the migration's content type renames.
    pub content_type: &'a str,
    /// Which stored copy of the leaf on the site the document is.
    pub variant: DocVariant,
}

/// Why a closure stopped its migration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationError(pub String);

impl fmt::Display for MigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MigrationError {}

/// A closure of a plan.
type Transform = Box<dyn Fn(&mut Fields, &DocInfo<'_>) -> Result<(), MigrationError> + Send + Sync>;

/// A closure and the handle it applies to.
struct Step {
    handle: String,
    transform: Transform,
}

/// The transformations of one migration, declared by [`ContentMigration::up`].
///
/// For each document the steps apply in a fixed order, whatever the order of the calls: content
/// type renames, block renames, `content_type` closures, `block` closures. Renames apply in call
/// order, so `a` to `b` followed by `b` to `c` turns `a` into `c`. A block is any JSON object with
/// the string members `_uid` and `_type`, at any depth of the document; it is found without the
/// schema description.
pub struct MigrationPlan {
    content_type_renames: Vec<(String, String)>,
    block_renames: Vec<(String, String)>,
    content_types: Vec<Step>,
    blocks: Vec<Step>,
}

impl fmt::Debug for MigrationPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let handles = |steps: &[Step]| -> Vec<String> {
            steps.iter().map(|step| step.handle.clone()).collect()
        };
        f.debug_struct("MigrationPlan")
            .field("content_type_renames", &self.content_type_renames)
            .field("block_renames", &self.block_renames)
            .field("content_types", &handles(&self.content_types))
            .field("blocks", &handles(&self.blocks))
            .finish()
    }
}

impl MigrationPlan {
    /// Renames a content type: every leaf of `from` becomes a leaf of `to`.
    pub fn rename_content_type(&mut self, from: &str, to: &str) -> &mut Self {
        self.content_type_renames
            .push((from.to_owned(), to.to_owned()));
        self
    }

    /// Renames a block type: every block object with `_type` = `from`, at any depth, gets `_type` =
    /// `to`.
    pub fn rename_block(&mut self, from: &str, to: &str) -> &mut Self {
        self.block_renames.push((from.to_owned(), to.to_owned()));
        self
    }

    /// Transforms every document of the leaves of one content type: the working draft, the live
    /// version, the scheduled snapshot and every revision, on every site. `handle` is matched
    /// against the leaf's content type after the renames.
    pub fn content_type(
        &mut self,
        handle: &str,
        f: impl Fn(&mut Fields, &DocInfo<'_>) -> Result<(), MigrationError> + Send + Sync + 'static,
    ) -> &mut Self {
        self.content_types.push(Step {
            handle: handle.to_owned(),
            transform: Box::new(f),
        });
        self
    }

    /// Transforms every block object of one type, at any depth of any document. `handle` is matched
    /// against `_type` after the renames; a block is visited before the blocks nested inside it.
    /// The closure gets the block object itself, `_uid` and `_type` included.
    pub fn block(
        &mut self,
        handle: &str,
        f: impl Fn(&mut Fields, &DocInfo<'_>) -> Result<(), MigrationError> + Send + Sync + 'static,
    ) -> &mut Self {
        self.blocks.push(Step {
            handle: handle.to_owned(),
            transform: Box::new(f),
        });
        self
    }
}

impl MigrationPlan {
    /// An empty plan, for a migration's `up` to fill.
    pub(crate) fn new() -> MigrationPlan {
        MigrationPlan {
            content_type_renames: Vec::new(),
            block_renames: Vec::new(),
            content_types: Vec::new(),
            blocks: Vec::new(),
        }
    }

    /// The content type renames, in call order.
    pub(crate) fn content_type_renames(&self) -> &[(String, String)] {
        &self.content_type_renames
    }

    /// The content type a leaf of `handle` has after the renames, applied in call order.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn renamed_content_type(&self, handle: &str) -> String {
        let mut current = handle.to_owned();
        for (from, to) in &self.content_type_renames {
            if current == *from {
                current.clone_from(to);
            }
        }
        current
    }

    /// Applies the steps that change a document to one stored document: the block renames, then the
    /// `content_type` closures whose handle is `info.content_type` (the leaf's content type after
    /// the renames), then the `block` closures, each in call order. A closure's `Err` stops at once
    /// and leaves the document partly transformed: the caller discards it.
    pub(crate) fn apply(
        &self,
        document: &mut Fields,
        info: &DocInfo<'_>,
    ) -> Result<(), MigrationError> {
        if !self.block_renames.is_empty() {
            visit_blocks(document, &mut |block| {
                rename(block, &self.block_renames);
                Ok(())
            })?;
        }
        for step in &self.content_types {
            if step.handle == info.content_type {
                (step.transform)(document, info)?;
            }
        }
        for step in &self.blocks {
            visit_blocks(document, &mut |block| {
                if block_type(block) == Some(step.handle.as_str()) {
                    (step.transform)(block, info)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}

/// The `_type` of a block object, or `None` when the object is no block.
fn block_type(object: &Fields) -> Option<&str> {
    match (object.get("_uid"), object.get("_type")) {
        (Some(Value::String(_)), Some(Value::String(handle))) => Some(handle),
        _ => None,
    }
}

/// Gives a block the type its renames lead to.
fn rename(block: &mut Fields, renames: &[(String, String)]) {
    let Some(mut current) = block_type(block).map(str::to_owned) else {
        return;
    };
    for (from, to) in renames {
        if current == *from {
            current.clone_from(to);
        }
    }
    block.insert("_type".to_owned(), Value::String(current));
}

/// Calls `f` with every block object below the document's top level, depth first: a block before
/// the blocks nested inside it, and those as `f` left them.
fn visit_blocks(
    document: &mut Fields,
    f: &mut dyn FnMut(&mut Fields) -> Result<(), MigrationError>,
) -> Result<(), MigrationError> {
    for value in document.values_mut() {
        visit_value(value, f)?;
    }
    Ok(())
}

fn visit_value(
    value: &mut Value,
    f: &mut dyn FnMut(&mut Fields) -> Result<(), MigrationError>,
) -> Result<(), MigrationError> {
    match value {
        Value::Object(object) => {
            if block_type(object).is_some() {
                f(object)?;
            }
            for nested in object.values_mut() {
                visit_value(nested, f)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                visit_value(item, f)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;

    fn leaf() -> LeafId {
        "0b7c0000-0000-4000-8000-000000000001"
            .parse()
            .expect("a leaf id")
    }

    fn info(content_type: &str, variant: DocVariant) -> DocInfo<'_> {
        DocInfo {
            leaf: leaf(),
            site: "main-en",
            content_type,
            variant,
        }
    }

    fn document(value: Value) -> Fields {
        match value {
            Value::Object(fields) => fields,
            other => panic!("not an object: {other}"),
        }
    }

    fn quote(uid: &str, text: &str) -> Value {
        json!({ "_uid": uid, "_type": "quote", "quote": text, "author": "" })
    }

    /// A post with a quote, and a wrap holding a wrap holding a quote.
    fn nested() -> Fields {
        document(json!({
            "title": "One",
            "blocks": [
                quote("a", "a"),
                {
                    "_uid": "w1",
                    "_type": "wrap",
                    "inner": [{ "_uid": "w2", "_type": "wrap", "inner": [quote("b", "b")] }],
                },
            ],
        }))
    }

    fn shout(fields: &mut Fields, _: &DocInfo<'_>) -> Result<(), MigrationError> {
        if let Some(Value::String(text)) = fields.get_mut("quote") {
            *text = text.to_uppercase();
        }
        Ok(())
    }

    #[test]
    fn a_block_closure_reaches_blocks_at_any_depth_and_keeps_their_uids() {
        let mut plan = MigrationPlan::new();
        plan.block("quote", shout);
        let mut doc = nested();

        plan.apply(&mut doc, &info("post", DocVariant::WorkingDraft))
            .expect("applies");

        assert_eq!(
            doc["blocks"][0],
            json!({ "_uid": "a", "_type": "quote", "quote": "A", "author": "" })
        );
        assert_eq!(
            doc["blocks"][1]["inner"][0]["inner"][0],
            json!({ "_uid": "b", "_type": "quote", "quote": "B", "author": "" })
        );
        assert_eq!(doc["title"], "One");
    }

    #[test]
    fn a_block_rename_changes_only_the_type_of_matching_blocks() {
        let mut plan = MigrationPlan::new();
        plan.rename_block("quote", "cite");
        let mut doc = nested();

        plan.apply(&mut doc, &info("post", DocVariant::LiveVersion))
            .expect("applies");

        assert_eq!(
            doc["blocks"][0],
            json!({ "_uid": "a", "_type": "cite", "quote": "a", "author": "" })
        );
        assert_eq!(doc["blocks"][1]["_type"], "wrap");
        assert_eq!(doc["blocks"][1]["inner"][0]["_type"], "wrap");
        assert_eq!(doc["blocks"][1]["inner"][0]["inner"][0]["_type"], "cite");
    }

    #[test]
    fn an_object_without_a_string_uid_or_type_is_no_block() {
        let mut plan = MigrationPlan::new();
        plan.rename_block("quote", "cite").block("quote", shout);
        let mut doc = document(json!({
            "a": { "_type": "quote", "quote": "x" },
            "b": { "_uid": 7, "_type": "quote", "quote": "x" },
            "c": { "_uid": "c", "_type": null, "quote": "x" },
            "_uid": "top",
            "_type": "quote",
            "quote": "top",
        }));
        let before = doc.clone();

        plan.apply(&mut doc, &info("post", DocVariant::WorkingDraft))
            .expect("applies");

        // The document's top level is the leaf's fields, never a block.
        assert_eq!(doc, before);
    }

    #[test]
    fn the_steps_apply_in_their_fixed_order_whatever_the_call_order() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut plan = MigrationPlan::new();
        let log = Arc::clone(&seen);
        plan.block("cite", move |block, _| {
            log.lock()
                .expect("log")
                .push(format!("block {}", block["_uid"]));
            Ok(())
        });
        let log = Arc::clone(&seen);
        plan.content_type("story", move |fields, info| {
            log.lock().expect("log").push(format!(
                "content type {} {}",
                info.content_type, fields["title"]
            ));
            Ok(())
        });
        plan.rename_block("quote", "cite");
        plan.rename_content_type("post", "story");
        let mut doc = nested();

        // The runner renames the leaf first, so the document is seen under its new handle.
        let renamed = plan.renamed_content_type("post");
        plan.apply(&mut doc, &info(&renamed, DocVariant::Revision(2)))
            .expect("applies");

        assert_eq!(renamed, "story");
        assert_eq!(
            *seen.lock().expect("log"),
            ["content type story \"One\"", "block \"a\"", "block \"b\""]
        );
    }

    #[test]
    fn a_closure_for_the_old_handle_of_a_renamed_content_type_does_not_run() {
        let mut plan = MigrationPlan::new();
        plan.rename_content_type("post", "story")
            .content_type("post", |fields, _| {
                fields.insert("title".to_owned(), json!("changed"));
                Ok(())
            });
        let mut doc = nested();
        let renamed = plan.renamed_content_type("post");

        plan.apply(&mut doc, &info(&renamed, DocVariant::WorkingDraft))
            .expect("applies");

        assert_eq!(doc["title"], "One");
    }

    #[test]
    fn renames_chain_in_call_order() {
        let mut plan = MigrationPlan::new();
        plan.rename_content_type("a", "b")
            .rename_content_type("b", "c")
            .rename_block("quote", "cite")
            .rename_block("cite", "line");
        let mut doc = nested();

        plan.apply(&mut doc, &info("c", DocVariant::WorkingDraft))
            .expect("applies");

        assert_eq!(plan.renamed_content_type("a"), "c");
        assert_eq!(plan.renamed_content_type("b"), "c");
        assert_eq!(plan.renamed_content_type("post"), "post");
        assert_eq!(doc["blocks"][0]["_type"], "line");
        assert_eq!(plan.content_type_renames().len(), 2);
    }

    #[test]
    fn closures_of_one_kind_run_in_call_order_each_over_the_whole_document() {
        let mut plan = MigrationPlan::new();
        plan.block("wrap", |block, _| {
            // The outer wrap marks the quotes nested in it before the quote closure runs.
            if block["_uid"] == "w1" {
                let inner = &mut block["inner"][0]["inner"][0];
                inner["quote"] = json!("marked");
            }
            Ok(())
        })
        .block("quote", shout)
        .content_type("post", |fields, _| {
            fields.insert("summary".to_owned(), json!("first"));
            Ok(())
        })
        .content_type("post", |fields, _| {
            let first = fields["summary"].as_str().unwrap_or_default().to_owned();
            fields.insert("summary".to_owned(), json!(format!("{first} second")));
            Ok(())
        });
        let mut doc = nested();

        plan.apply(&mut doc, &info("post", DocVariant::WorkingDraft))
            .expect("applies");

        assert_eq!(doc["summary"], "first second");
        assert_eq!(doc["blocks"][1]["inner"][0]["inner"][0]["quote"], "MARKED");
        assert_eq!(doc["blocks"][0]["quote"], "A");
    }

    #[test]
    fn a_block_is_visited_before_the_blocks_nested_inside_it() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&order);
        let mut plan = MigrationPlan::new();
        plan.block("wrap", move |block, _| {
            log.lock().expect("log").push(block["_uid"].to_string());
            // A block the closure adds inside is visited too, after its parent.
            if block["_uid"] == "w2" {
                block["inner"]
                    .as_array_mut()
                    .expect("inner")
                    .push(json!({ "_uid": "w3", "_type": "wrap", "inner": [] }));
            }
            Ok(())
        });
        let mut doc = nested();

        plan.apply(&mut doc, &info("post", DocVariant::WorkingDraft))
            .expect("applies");

        assert_eq!(*order.lock().expect("log"), ["\"w1\"", "\"w2\"", "\"w3\""]);
    }

    #[test]
    fn a_closure_sees_where_the_document_is_stored_and_its_err_stops_the_plan() {
        let mut plan = MigrationPlan::new();
        plan.content_type("post", |fields, info| {
            if info.variant == DocVariant::WorkingDraft && fields["title"] == "FAIL" {
                return Err(MigrationError(format!("cannot migrate {}", info.site)));
            }
            fields.insert("intro".to_owned(), json!("seen"));
            Ok(())
        })
        .block("quote", |_, _| {
            Err(MigrationError("never reached".to_owned()))
        });
        let mut failing = document(json!({ "title": "FAIL" }));
        let mut live = document(json!({ "title": "FAIL" }));

        let error = plan
            .apply(&mut failing, &info("post", DocVariant::WorkingDraft))
            .expect_err("fails");
        plan.apply(&mut live, &info("post", DocVariant::LiveVersion))
            .expect("the live version migrates");

        assert_eq!(error, MigrationError("cannot migrate main-en".to_owned()));
        assert_eq!(error.to_string(), "cannot migrate main-en");
        assert_eq!(live["intro"], "seen");
        assert!(!failing.contains_key("intro"));
    }

    #[test]
    fn a_plan_lists_its_steps_in_its_debug_form() {
        let mut plan = MigrationPlan::new();
        plan.rename_block("quote", "cite").block("cite", shout);

        let text = format!("{plan:?}");

        assert!(text.contains("(\"quote\", \"cite\")"), "{text}");
        assert!(text.contains("blocks: [\"cite\"]"), "{text}");
    }
}
