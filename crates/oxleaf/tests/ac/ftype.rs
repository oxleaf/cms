//! FTYPE: documents, field paths, validation and the field types.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on and the functions the UX fixture's ACs check again on its documents (`title_of`,
//! `value_at`, `indexed_keys`, `shared_keys`, `schema_path`); they carry no AC ID. Every test
//! runs on both databases.

use std::collections::BTreeSet;
use std::str::FromStr;

use oxleaf::prelude::{AssetId, ContentType as _, LeafId};
use oxleaf::schema::{
    Applied, ApplyError, AssetFacts, FieldPath, Fields, LeafFacts, MESSAGE_KEYS, Problem,
    RefLookup, RefTarget, RefVia, Reference, SchemaDescription, SchemaError, Tier,
};
use oxleaf::storage::Variant;
use oxleaf::testing::{Fixture, TestApp};
use serde_json::{Value, json};

use crate::schemas::kitchen::{self, InnerBlock, KBlock, Kitchen, Mode, Person, Tag, TestLookup};
use crate::schemas::kitchen::{A_DOC, A_IMAGE, A_IMAGE2, A_IMAGE3, A_IMAGE4};
use crate::schemas::kitchen::{L_KITCHEN, L_PERSON, L_UNKNOWN, U1, U2, U3, U4, U5, U6};
use crate::schemas::{asset_lab, describe, media, recursive, titled};

/// The JSON object of a test, as a document.
fn doc(value: Value) -> Fields {
    match value {
        Value::Object(fields) => fields,
        other => panic!("not an object: {other}"),
    }
}

/// The blank document of `Kitchen`, as AC-FTYPE-01 states it.
fn kitchen_blank() -> Value {
    json!({
        "title": "", "notes": "", "minutes": null, "stars": 3, "ratio": null, "flag": false,
        "starts_at": null, "day": null, "contact": null, "mode": "fast", "level": null, "tags": [],
        "owner": null, "friends": [], "any": null, "cover": null, "gallery": [], "cta": null,
        "link": null, "body": { "type": "doc", "content": [ { "type": "paragraph" } ] },
        "blocks": [], "meta": { "keywords": "", "score": null }, "rows": []
    })
}

/// The field handles of `Kitchen` in declaration order.
const KITCHEN_FIELDS: [&str; 23] = [
    "title",
    "notes",
    "minutes",
    "stars",
    "ratio",
    "flag",
    "starts_at",
    "day",
    "contact",
    "mode",
    "level",
    "tags",
    "owner",
    "friends",
    "any",
    "cover",
    "gallery",
    "cta",
    "link",
    "body",
    "blocks",
    "meta",
    "rows",
];

fn keys(fields: &Fields) -> Vec<&str> {
    fields.keys().map(String::as_str).collect()
}

/// `apply(input)`: `apply("kitchen", None, input, the test lookup)`.
fn apply(description: &SchemaDescription, input: Value) -> Result<Applied, ApplyError> {
    description.apply("kitchen", None, &doc(input), &TestLookup)
}

/// `apply("kitchen", Some(stored), input, the test lookup)`.
fn apply_to(
    description: &SchemaDescription,
    stored: &Fields,
    input: Value,
) -> Result<Applied, ApplyError> {
    description.apply("kitchen", Some(stored), &doc(input), &TestLookup)
}

/// The result of a write that must pass.
#[track_caller]
fn applied(result: Result<Applied, ApplyError>) -> Applied {
    match result {
        Ok(applied) => applied,
        Err(error) => panic!("expected Applied, got {error}"),
    }
}

/// The problems of a write that must be refused, as JSON.
#[track_caller]
fn refused(result: Result<Applied, ApplyError>) -> Vec<Value> {
    match result {
        Err(ApplyError::Invalid(problems)) => {
            assert!(!problems.is_empty(), "Invalid is never empty");
            as_json(&problems)
        }
        Err(ApplyError::Schema(error)) => panic!("expected Invalid, got {error}"),
        Ok(applied) => panic!(
            "expected Invalid, got Applied with {}",
            Value::Object(applied.document)
        ),
    }
}

fn as_json(problems: &[Problem]) -> Vec<Value> {
    problems
        .iter()
        .map(|problem| serde_json::to_value(problem).expect("serializable"))
        .collect()
}

/// A problem as JSON.
fn problem(path: &str, key: &str, args: Value, tier: &str) -> Value {
    json!({ "path": path, "key": key, "args": args, "tier": tier })
}

/// A save-tier problem without arguments, as JSON.
fn save(path: &str, key: &str) -> Value {
    problem(path, key, json!({}), "save")
}

/// The (path, key) pairs of problems.
fn located(problems: &[Value]) -> Vec<(String, String)> {
    problems
        .iter()
        .map(|problem| {
            (
                problem["path"].as_str().expect("a path").to_owned(),
                problem["key"].as_str().expect("a key").to_owned(),
            )
        })
        .collect()
}

fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(path, key)| ((*path).to_owned(), (*key).to_owned()))
        .collect()
}

#[laravel::test]
async fn ac_ftype_01_blank_sets_every_field_to_its_default() {
    let description = describe(kitchen::configure).await;

    let blank = description.blank("kitchen").expect("kitchen is known");

    assert_eq!(Value::Object(blank.clone()), kitchen_blank());
    // Exactly the fields of the content type, in the description's order.
    assert_eq!(keys(&blank), KITCHEN_FIELDS);
}

#[laravel::test]
async fn ac_ftype_02_apply_to_a_new_document_sets_the_input_over_the_blank_document() {
    let description = describe(kitchen::configure).await;

    let applied = applied(apply(&description, json!({ "title": "Soup" })));

    let mut expected = kitchen_blank();
    expected["title"] = json!("Soup");
    assert_eq!(Value::Object(applied.document.clone()), expected);
    assert_eq!(keys(&applied.document), KITCHEN_FIELDS);
    assert_eq!(applied.changed, ["title"]);
}

#[laravel::test]
async fn ac_ftype_03_apply_to_a_stored_document_patches_the_named_fields_only() {
    let description = describe(kitchen::configure).await;
    let stored = applied(apply(&description, json!({ "title": "Soup" }))).document;

    let applied = applied(apply_to(&description, &stored, json!({ "notes": "Slow" })));

    assert_eq!(applied.document["notes"], json!("Slow"));
    assert_eq!(applied.document["title"], json!("Soup"));
    assert_eq!(
        keys(&applied.document).into_iter().collect::<BTreeSet<_>>(),
        keys(&stored).into_iter().collect::<BTreeSet<_>>()
    );
    for (handle, value) in &stored {
        if handle != "notes" {
            assert_eq!(&applied.document[handle], value, "{handle}");
        }
    }
    assert_eq!(applied.changed, ["notes"]);
}

#[laravel::test]
async fn ac_ftype_04_an_unknown_input_key_refuses_the_write() {
    let description = describe(kitchen::configure).await;

    let problems = refused(apply(&description, json!({ "title": "Soup", "nope": 1 })));

    assert_eq!(
        problems,
        [json!({ "path": "nope", "key": "validation.unknownField", "args": {}, "tier": "save" })]
    );
}

#[laravel::test]
async fn ac_ftype_05_unknown_stored_keys_stay_in_storage_but_not_in_the_read_form() {
    let description = describe(kitchen::configure).await;
    let mut stored = doc(kitchen_blank());
    stored.insert("legacy".to_owned(), json!("kept"));

    let applied = applied(apply_to(&description, &stored, json!({ "title": "Soup" })));
    let read = description
        .read("kitchen", &applied.document)
        .expect("kitchen is known");

    assert_eq!(applied.document["legacy"], json!("kept"));
    assert_eq!(applied.document["title"], json!("Soup"));
    assert!(!read.contains_key("legacy"));
    assert_eq!(read["title"], json!("Soup"));
}

#[laravel::test]
async fn ac_ftype_06_reading_the_empty_object_gives_the_blank_document() {
    let description = describe(kitchen::configure).await;

    let read = description
        .read("kitchen", &Fields::new())
        .expect("kitchen is known");

    assert_eq!(Value::Object(read.clone()), kitchen_blank());
    assert_eq!(keys(&read), KITCHEN_FIELDS);
}

#[laravel::test]
async fn ac_ftype_07_unreadable_values_read_as_their_defaults() {
    let description = describe(kitchen::configure).await;
    let stored = doc(json!({
        "title": 5, "minutes": "x", "stars": null, "flag": "yes", "mode": "warp", "tags": "red",
        "owner": 12, "meta": [], "rows": {}, "body": "text"
    }));

    let read = description
        .read("kitchen", &stored)
        .expect("kitchen is known");

    assert_eq!(read["title"], json!(""));
    assert_eq!(read["minutes"], Value::Null);
    assert_eq!(read["stars"], json!(3));
    assert_eq!(read["flag"], json!(false));
    assert_eq!(read["mode"], json!("fast"));
    assert_eq!(read["tags"], json!([]));
    assert_eq!(read["owner"], Value::Null);
    assert_eq!(read["meta"], json!({ "keywords": "", "score": null }));
    assert_eq!(read["rows"], json!([]));
    assert_eq!(
        read["body"],
        json!({ "type": "doc", "content": [ { "type": "paragraph" } ] })
    );
    // Nothing else of the stored document survives: the rest is the blank document.
    assert_eq!(Value::Object(read), kitchen_blank());
}

#[laravel::test]
async fn ac_ftype_08_read_is_idempotent_and_same_compares_by_meaning() {
    let description = describe(kitchen::configure).await;
    let a = doc(json!({ "title": "Soup", "legacy": 1 }));
    let b: Fields = applied(apply(&description, json!({ "title": "Soup" })))
        .document
        .into_iter()
        .rev()
        .collect();
    assert_eq!(b.keys().next().map(String::as_str), Some("rows"));

    let read_a = description.read("kitchen", &a).expect("kitchen is known");
    let read_read_a = description
        .read("kitchen", &read_a)
        .expect("kitchen is known");

    assert_eq!(read_read_a, read_a);
    assert_eq!(keys(&read_read_a), KITCHEN_FIELDS);
    assert_eq!(description.same("kitchen", &a, &b), Ok(true));
}

#[laravel::test]
async fn ac_ftype_09_problems_come_in_the_order_of_the_description() {
    let description = describe(kitchen::configure).await;

    let problems = refused(apply(
        &description,
        json!({ "contact": "x", "title": "123456789012345678901", "minutes": 99 }),
    ));

    assert_eq!(
        located(&problems),
        pairs(&[
            ("title", "validation.maxLength"),
            ("minutes", "validation.intRange"),
            ("contact", "validation.email"),
        ])
    );
}

#[laravel::test]
async fn ac_ftype_10_a_document_larger_than_one_mebibyte_is_refused() {
    let description = describe(kitchen::configure).await;

    let problems = refused(apply(
        &description,
        json!({ "notes": "a".repeat(1_048_577) }),
    ));

    assert!(
        problems.contains(&problem(
            "",
            "validation.documentTooLarge",
            json!({ "max_bytes": 1_048_576 }),
            "save"
        )),
        "{problems:?}"
    );
}

#[test]
fn ac_ftype_12_the_typed_read_of_the_empty_object_takes_the_defaults() {
    let kitchen = Kitchen::from_fields(&Fields::new());

    assert_eq!(kitchen.stars, 3);
    assert_eq!(kitchen.mode, Mode::Fast);
    assert!(!kitchen.flag);
    assert_eq!(kitchen.minutes, None);
    assert_eq!(kitchen.level, None);
    assert!(kitchen.tags.is_empty());
    assert_eq!(kitchen.blocks.len(), 0);
    assert_eq!(kitchen.rows.len(), 0);
    assert_eq!(kitchen.meta.keywords, "");
}

#[test]
fn ac_ftype_19_message_keys_are_the_table_of_5_8_without_missing_item() {
    // The table of message keys, in its order, without `validation.missingItem`.
    let table = [
        "validation.required",
        "validation.email",
        "validation.maxLength",
        "validation.intRange",
        "blocks.min",
        "blocks.max",
        "blocks.plural",
        "blocks.notAllowed",
        "validation.intMin",
        "validation.intMax",
        "validation.int",
        "validation.numberRange",
        "validation.numberMin",
        "validation.numberMax",
        "validation.number",
        "validation.dateTime",
        "validation.date",
        "validation.option",
        "validation.maxChoices",
        "validation.minChoices",
        "validation.minItems",
        "validation.duplicate",
        "validation.url",
        "validation.urlSuffix",
        "validation.phone",
        "validation.linkType",
        "validation.embedProvider",
        "validation.embedTitle",
        "validation.targetType",
        "validation.assetType",
        "validation.singleLine",
        "validation.controlCharacter",
        "validation.type",
        "validation.unknownField",
        "validation.uid",
        "validation.nesting",
        "validation.documentTooLarge",
        "validation.richText",
    ];

    let listed: BTreeSet<&str> = MESSAGE_KEYS.iter().copied().collect();

    assert_eq!(listed.len(), MESSAGE_KEYS.len(), "a key is listed twice");
    assert_eq!(listed, table.into_iter().collect::<BTreeSet<_>>());
    assert!(!listed.contains("validation.missingItem"));
}

#[laravel::test]
async fn ac_ftype_23_text_length_counts_code_points() {
    let description = describe(kitchen::configure).await;

    let twenty = applied(apply(&description, json!({ "title": "a".repeat(20) })));
    let twenty_one = refused(apply(&description, json!({ "title": "a".repeat(21) })));
    let emoji = applied(apply(
        &description,
        json!({ "title": "\u{1F600}".repeat(20) }),
    ));

    assert_eq!(twenty.document["title"], json!("a".repeat(20)));
    assert_eq!(
        twenty_one,
        [
            json!({ "path": "title", "key": "validation.maxLength", "args": { "max": 20 }, "tier": "save" })
        ]
    );
    assert_eq!(emoji.document["title"], json!("\u{1F600}".repeat(20)));
}

#[laravel::test]
async fn ac_ftype_24_single_line_text_refuses_line_breaks_and_multiline_normalizes_them() {
    let description = describe(kitchen::configure).await;

    let single = refused(apply(&description, json!({ "title": "a\nb" })));
    let multiline = applied(apply(&description, json!({ "notes": "a\r\nb\rc" })));

    assert_eq!(single, [save("title", "validation.singleLine")]);
    assert_eq!(multiline.document["notes"], json!("a\nb\nc"));
}

#[laravel::test]
async fn ac_ftype_25_blank_text_is_stored_as_given_and_is_empty_for_required() {
    let description = describe(kitchen::configure).await;

    let applied = applied(apply(&description, json!({ "title": "  \t " })));
    let publish = description
        .publish_problems("kitchen", &applied.document)
        .expect("kitchen is known");

    assert_eq!(applied.document["title"], json!("  \t "));
    assert!(
        as_json(&publish).contains(
            &json!({ "path": "title", "key": "validation.required", "args": {}, "tier": "publish" })
        ),
        "{publish:?}"
    );
}

#[laravel::test]
async fn ac_ftype_26_text_refuses_a_non_string_and_takes_null_as_empty() {
    let description = describe(kitchen::configure).await;

    let number = refused(apply(&description, json!({ "title": 5 })));
    let null = applied(apply(&description, json!({ "notes": null })));

    assert_eq!(number, [save("title", "validation.type")]);
    assert_eq!(null.document["notes"], json!(""));
}

#[laravel::test]
async fn ac_ftype_27_an_integer_field_takes_whole_numbers_within_its_bounds() {
    let description = describe(kitchen::configure).await;

    for input in [json!(0), json!(61), json!(2.5), json!("5")] {
        assert_eq!(
            refused(apply(&description, json!({ "minutes": input.clone() }))),
            [
                json!({ "path": "minutes", "key": "validation.intRange", "args": { "min": 1, "max": 60 }, "tier": "save" })
            ],
            "minutes {input}"
        );
    }
    for (input, stored) in [(json!(1), 1), (json!(60), 60), (json!(5.0), 5)] {
        let applied = applied(apply(&description, json!({ "minutes": input.clone() })));
        assert_eq!(
            applied.document["minutes"],
            json!(stored),
            "minutes {input}"
        );
        assert_eq!(
            applied.document["minutes"].as_i64(),
            Some(stored),
            "minutes {input} is stored as an integer"
        );
        assert!(!applied.document["minutes"].is_f64(), "minutes {input}");
    }
}

#[laravel::test]
async fn ac_ftype_28_null_is_empty_only_on_a_nullable_number() {
    let description = describe(kitchen::configure).await;

    let minutes = applied(apply(&description, json!({ "minutes": null })));
    let stars = refused(apply(&description, json!({ "stars": null })));
    let nothing = applied(apply(&description, json!({})));

    assert_eq!(minutes.document["minutes"], Value::Null);
    assert_eq!(
        stars,
        [problem(
            "stars",
            "validation.intRange",
            json!({ "min": 1, "max": 5 }),
            "save"
        )]
    );
    assert_eq!(nothing.document["stars"], json!(3));
}

#[laravel::test]
async fn ac_ftype_29_a_decimal_field_checks_its_bounds_with_decimal_arguments() {
    let description = describe(kitchen::configure).await;

    let outside = refused(apply(&description, json!({ "ratio": 1.5 })));
    let inside = applied(apply(&description, json!({ "ratio": 0.25 })));

    // The arguments are floats; `json!` keeps 0.0 apart from 0.
    assert_eq!(
        outside,
        [problem(
            "ratio",
            "validation.numberRange",
            json!({ "min": 0.0, "max": 1.0 }),
            "save"
        )]
    );
    assert_ne!(outside[0]["args"], json!({ "min": 0, "max": 1 }));
    assert_eq!(inside.document["ratio"], json!(0.25));
}

#[laravel::test]
async fn ac_ftype_30_an_integer_outside_the_integer_range_is_refused() {
    let description = describe(kitchen::configure).await;

    let above = refused(apply(
        &description,
        json!({ "meta": { "score": 9_007_199_254_740_992_i64 } }),
    ));
    let largest = applied(apply(
        &description,
        json!({ "meta": { "score": 9_007_199_254_740_991_i64 } }),
    ));

    assert_eq!(above, [save("meta.score", "validation.int")]);
    assert_eq!(
        largest.document["meta"],
        json!({ "keywords": "", "score": 9_007_199_254_740_991_i64 })
    );
}

#[laravel::test]
async fn ac_ftype_31_a_boolean_takes_true_or_false_only() {
    let description = describe(kitchen::configure).await;

    let text = refused(apply(&description, json!({ "flag": "yes" })));
    let null = refused(apply(&description, json!({ "flag": null })));
    let flag = applied(apply(&description, json!({ "flag": true })));

    assert_eq!(text, [save("flag", "validation.type")]);
    assert_eq!(null, [save("flag", "validation.type")]);
    assert_eq!(flag.document["flag"], json!(true));
}

#[laravel::test]
async fn ac_ftype_32_a_date_time_is_stored_in_utc_with_whole_seconds() {
    let description = describe(kitchen::configure).await;

    let applied = applied(apply(
        &description,
        json!({ "starts_at": "2026-12-03T10:15:30.750+01:00" }),
    ));

    assert_eq!(applied.document["starts_at"], json!("2026-12-03T09:15:30Z"));
}

#[laravel::test]
async fn ac_ftype_33_anything_but_an_rfc_3339_date_time_is_refused() {
    let description = describe(kitchen::configure).await;

    for input in [
        json!("2026-13-01T00:00:00Z"),
        json!("2026-12-03T10:15"),
        json!("tomorrow"),
        json!(1_764_583_200),
    ] {
        assert_eq!(
            refused(apply(&description, json!({ "starts_at": input.clone() }))),
            [save("starts_at", "validation.dateTime")],
            "starts_at {input}"
        );
    }
}

#[laravel::test]
async fn ac_ftype_34_a_date_is_a_calendar_date_that_exists() {
    let description = describe(kitchen::configure).await;

    let missing = refused(apply(&description, json!({ "day": "2026-02-30" })));
    let time = refused(apply(
        &description,
        json!({ "day": "2026-02-28T00:00:00Z" }),
    ));
    let day = applied(apply(&description, json!({ "day": "2026-02-28" })));

    assert_eq!(missing, [save("day", "validation.date")]);
    assert_eq!(time, [save("day", "validation.date")]);
    assert_eq!(day.document["day"], json!("2026-02-28"));
}

#[laravel::test]
async fn ac_ftype_36_an_email_is_trimmed_checked_and_empty_as_null() {
    let description = describe(kitchen::configure).await;

    let invalid = refused(apply(&description, json!({ "contact": "not-an-email" })));
    let padded = applied(apply(
        &description,
        json!({ "contact": "  ada@oxleaf.test \n" }),
    ));
    let empty = applied(apply(&description, json!({ "contact": "" })));

    assert_eq!(invalid, [save("contact", "validation.email")]);
    assert_eq!(padded.document["contact"], json!("ada@oxleaf.test"));
    assert_eq!(empty.document["contact"], Value::Null);
}

#[laravel::test]
async fn ac_ftype_37_a_select_takes_an_option_and_null_only_when_nullable() {
    let description = describe(kitchen::configure).await;

    let medium = refused(apply(&description, json!({ "level": "medium" })));
    let no_level = applied(apply(&description, json!({ "level": null })));
    let no_mode = refused(apply(&description, json!({ "mode": null })));
    let slow = applied(apply(&description, json!({ "mode": "slow" })));

    assert_eq!(medium, [save("level", "validation.option")]);
    assert_eq!(no_level.document["level"], Value::Null);
    assert_eq!(no_mode, [save("mode", "validation.option")]);
    assert_eq!(slow.document["mode"], json!("slow"));
}

#[laravel::test]
async fn ac_ftype_38_a_multi_select_is_stored_without_duplicates_in_declaration_order() {
    let description = describe(kitchen::configure).await;

    let applied = applied(apply(
        &description,
        json!({ "tags": ["blue", "red", "blue"] }),
    ));

    assert_eq!(applied.document["tags"], json!(["red", "blue"]));
}

#[laravel::test]
async fn ac_ftype_39_a_multi_select_refuses_too_many_values_and_unknown_ones() {
    let description = describe(kitchen::configure).await;

    let three = refused(apply(
        &description,
        json!({ "tags": ["red", "green", "blue"] }),
    ));
    let purple = refused(apply(&description, json!({ "tags": ["purple"] })));

    assert_eq!(
        three,
        [problem(
            "tags",
            "validation.maxChoices",
            json!({ "max": 2 }),
            "save"
        )]
    );
    assert_eq!(purple, [save("tags", "validation.option")]);
}

#[laravel::test]
async fn ac_ftype_40_a_multi_select_and_a_select_drop_values_that_are_not_options() {
    let description = describe(kitchen::configure).await;
    let stored = doc(json!({ "tags": ["red", "purple"], "level": "medium" }));

    let read = description
        .read("kitchen", &stored)
        .expect("kitchen is known");

    assert_eq!(read["tags"], json!(["red"]));
    assert_eq!(read["level"], Value::Null);
}

#[laravel::test]
async fn ac_ftype_41_a_relation_target_is_stored_in_lowercase() {
    let description = describe(kitchen::configure).await;

    let applied = applied(apply(
        &description,
        json!({ "owner": L_PERSON.to_uppercase() }),
    ));

    assert_eq!(applied.document["owner"], json!(L_PERSON));
    // `L_PERSON` has no letters, so its upper case is itself: identifiers with letters show that
    // the stored form is the lowercase one, for a single and a multiple relation and an asset.
    let lettered = applied_lettered(&description);
    assert_eq!(lettered["owner"], json!(LETTERED.to_lowercase()));
    assert_eq!(
        lettered["friends"],
        json!([LETTERED.to_lowercase(), L_PERSON])
    );
    assert_eq!(lettered["cover"], json!(A_IMAGE));
}

/// A leaf identifier with letters, unknown to the test lookup, in upper case.
const LETTERED: &str = "9B2C7C1E-5A0D-4A53-8F0E-2F3F1C6F7A10";

/// The document `apply` stores for identifiers with letters in upper case.
#[track_caller]
fn applied_lettered(description: &SchemaDescription) -> Fields {
    applied(apply(
        description,
        json!({
            "owner": LETTERED,
            "friends": [LETTERED, L_PERSON],
            "cover": A_IMAGE.to_uppercase()
        }),
    ))
    .document
}

#[laravel::test]
async fn ac_ftype_42_a_known_target_of_a_content_type_outside_to_is_refused() {
    let description = describe(kitchen::configure).await;

    let owner = refused(apply(&description, json!({ "owner": L_KITCHEN })));
    let any = applied(apply(&description, json!({ "any": L_KITCHEN })));

    assert_eq!(
        owner,
        [problem("owner", "validation.targetType", json!({}), "save")]
    );
    assert_eq!(any.document["any"], json!(L_KITCHEN));
}

#[laravel::test]
async fn ac_ftype_43_a_target_the_lookup_does_not_know_is_stored_without_a_problem() {
    let description = describe(kitchen::configure).await;

    let applied = applied(apply(&description, json!({ "owner": L_UNKNOWN })));
    let problems = as_json(
        &description
            .problems("kitchen", &applied.document, &TestLookup)
            .expect("kitchen is known"),
    );

    assert_eq!(applied.document["owner"], json!(L_UNKNOWN));
    assert!(
        problems.iter().all(|problem| problem["path"] != "owner"),
        "{problems:?}"
    );
}

#[laravel::test]
async fn ac_ftype_44_a_relation_refuses_what_is_not_a_uuid() {
    let description = describe(kitchen::configure).await;

    let owner = refused(apply(&description, json!({ "owner": "person-1" })));
    let friends = refused(apply(&description, json!({ "friends": [L_PERSON, 7] })));

    assert_eq!(owner, [save("owner", "validation.type")]);
    assert_eq!(friends, [save("friends", "validation.type")]);
}

#[laravel::test]
async fn ac_ftype_45_a_multiple_relation_refuses_duplicates_and_too_many_leaves() {
    let description = describe(kitchen::configure).await;

    let twice = refused(apply(
        &description,
        json!({ "friends": [L_PERSON, L_PERSON] }),
    ));
    let three = refused(apply(
        &description,
        json!({ "friends": [L_PERSON, L_UNKNOWN, "44444444-4444-4444-8444-444444444444"] }),
    ));

    assert_eq!(twice, [save("friends", "validation.duplicate")]);
    assert_eq!(
        three,
        [problem(
            "friends",
            "validation.maxChoices",
            json!({ "max": 2 }),
            "save"
        )]
    );
}

#[laravel::test]
async fn ac_ftype_46_an_asset_of_a_kind_outside_accept_is_refused() {
    let description = describe(kitchen::configure).await;

    let document = refused(apply(&description, json!({ "cover": A_DOC })));
    let image = applied(apply(&description, json!({ "cover": A_IMAGE })));

    assert_eq!(
        document,
        [problem("cover", "validation.assetType", json!({}), "save")]
    );
    assert_eq!(image.document["cover"], json!(A_IMAGE));
}

#[laravel::test]
async fn ac_ftype_47_a_multiple_asset_field_checks_its_maximum_and_minimum() {
    let description = describe(kitchen::configure).await;

    let four = refused(apply(
        &description,
        json!({ "gallery": [A_IMAGE, A_IMAGE2, A_IMAGE3, A_IMAGE4] }),
    ));
    let one = applied(apply(&description, json!({ "gallery": [A_IMAGE] })));
    let publish = as_json(
        &description
            .publish_problems("kitchen", &one.document)
            .expect("kitchen is known"),
    );

    assert_eq!(
        four,
        [problem(
            "gallery",
            "blocks.max",
            json!({ "max": 3 }),
            "save"
        )]
    );
    assert_eq!(one.document["gallery"], json!([A_IMAGE]));
    assert!(
        publish.contains(&problem(
            "gallery",
            "validation.minItems",
            json!({ "min": 2 }),
            "publish"
        )),
        "{publish:?}"
    );
}

#[laravel::test]
async fn ac_ftype_48_a_link_is_stored_in_its_canonical_form() {
    let description = describe(kitchen::configure).await;
    let stored = |link: Value| applied(apply(&description, json!({ "link": link }))).document;

    assert_eq!(
        stored(json!({ "type": "page", "leaf": L_KITCHEN, "text": "Go" }))["link"],
        json!({ "type": "page", "leaf": L_KITCHEN, "text": "Go" })
    );
    assert_eq!(
        stored(json!({ "type": "url", "url": " https://example.com/a ", "new_tab": true }))["link"],
        json!({ "type": "url", "url": "https://example.com/a", "new_tab": true, "text": null })
    );
    assert_eq!(
        stored(json!({ "type": "email", "email": "hi@example.com", "text": "" }))["link"],
        json!({ "type": "email", "email": "hi@example.com", "text": null })
    );
    assert_eq!(
        stored(json!({ "type": "phone", "phone": "+31 20 123 4567" }))["link"],
        json!({ "type": "phone", "phone": "+31 20 123 4567", "text": null })
    );
}

#[laravel::test]
async fn asset_links_and_page_suffixes_are_typed_and_indexed_by_identifier() {
    let description = describe(kitchen::configure).await;
    let result = applied(apply(
        &description,
        json!({
            "link": { "type": "asset", "asset": A_DOC.to_uppercase(), "text": "Prices", "new_tab": true, "href": "ignored" },
            "cta": { "type": "page", "leaf": L_KITCHEN, "suffix": " ?show=all#intro ", "new_tab": true }
        }),
    ));
    let fields = result.document;
    assert_eq!(
        fields["link"],
        json!({ "type": "asset", "asset": A_DOC, "text": "Prices", "new_tab": true })
    );
    assert_eq!(
        fields["cta"],
        json!({ "type": "page", "leaf": L_KITCHEN, "suffix": "?show=all#intro", "new_tab": true, "text": null })
    );
    let typed = Kitchen::from_fields(&fields);
    assert_eq!(typed.to_fields(), fields);
    let references = description
        .references("kitchen", &fields)
        .expect("known content type");
    assert_eq!(references.len(), 2);
    assert_eq!(
        references[0].target,
        RefTarget::Leaf(L_KITCHEN.parse().expect("a leaf id"))
    );
    assert_eq!(
        references[1].target,
        RefTarget::Asset(A_DOC.parse().expect("an asset id"))
    );
    assert!(
        references
            .iter()
            .all(|reference| reference.via == RefVia::Link)
    );
    assert_eq!(
        refused(apply(
            &description,
            json!({
                "cta": { "type": "asset", "asset": A_DOC }
            })
        )),
        [save("cta", "validation.linkType")]
    );
}

#[laravel::test]
async fn a_page_suffix_never_takes_the_place_of_the_route() {
    let description = describe(kitchen::configure).await;
    for suffix in [
        "/rss.xml",
        "//example.com",
        "javascript:void(0)",
        "#",
        "?",
        "#a b",
        "?foo\nbar",
    ] {
        let invalid = apply(
            &description,
            json!({
                "link": { "type": "page", "leaf": L_KITCHEN, "suffix": suffix }
            }),
        );
        assert_eq!(
            refused(invalid),
            [save("link", "validation.urlSuffix")],
            "{suffix}"
        );
    }
    let anchor = applied(apply(
        &description,
        json!({
            "link": { "type": "url", "url": "#section" }
        }),
    ));
    assert_eq!(
        anchor.document["link"],
        json!({
            "type": "url", "url": "#section", "new_tab": false, "text": null
        })
    );
}

#[laravel::test]
async fn ac_ftype_49_a_url_link_needs_a_full_http_or_https_url_or_an_anchor() {
    let description = describe(kitchen::configure).await;

    for url in [
        "/rss.xml",
        "#",
        "#bad anchor",
        "?foo",
        "ftp://example.com",
        "javascript:alert(1)",
        "example.com",
        "https://",
        "https://exa mple.com",
    ] {
        let problems = refused(apply(
            &description,
            json!({ "link": { "type": "url", "url": url } }),
        ));

        assert_eq!(problems, [save("link", "validation.url")], "{url}");
    }
}

#[laravel::test]
async fn ac_ftype_50_a_phone_link_needs_6_to_20_digits_and_only_phone_signs() {
    let description = describe(kitchen::configure).await;
    let phone = |phone: &str| {
        apply(
            &description,
            json!({ "link": { "type": "phone", "phone": phone } }),
        )
    };

    for invalid in ["12ab", "12345", "123456789012345678901"] {
        assert_eq!(
            refused(phone(invalid)),
            [save("link", "validation.phone")],
            "{invalid}"
        );
    }
    let valid = applied(phone("(020) 123-4567"));
    assert_eq!(
        valid.document["link"],
        json!({ "type": "phone", "phone": "(020) 123-4567", "text": null })
    );
}

#[laravel::test]
async fn ac_ftype_51_a_link_type_outside_link_types_is_refused() {
    let description = describe(kitchen::configure).await;

    let problems = refused(apply(
        &description,
        json!({ "cta": { "type": "email", "email": "hi@example.com" } }),
    ));

    assert_eq!(
        problems,
        [problem("cta", "validation.linkType", json!({}), "save")]
    );
}

#[laravel::test]
async fn ac_ftype_52_a_page_link_to_a_non_routable_leaf_is_refused() {
    let description = describe(kitchen::configure).await;

    let problems = refused(apply(
        &description,
        json!({ "link": { "type": "page", "leaf": L_PERSON } }),
    ));

    assert_eq!(problems, [save("link", "validation.targetType")]);
}

#[laravel::test]
async fn ac_ftype_53_an_incomplete_link_is_null_and_other_members_are_dropped() {
    let description = describe(kitchen::configure).await;

    let later = applied(apply(
        &description,
        json!({ "link": { "type": "page", "leaf": null, "text": "Later" } }),
    ));
    let extra = applied(apply(
        &description,
        json!({ "link": { "type": "page", "leaf": L_KITCHEN, "email": "hi@example.com", "url": "https://example.com" } }),
    ));

    assert_eq!(later.document["link"], Value::Null);
    assert_eq!(
        extra.document["link"],
        json!({ "type": "page", "leaf": L_KITCHEN, "text": null })
    );
}

#[laravel::test]
async fn ac_ftype_63_an_embedded_struct_is_checked_like_the_top_level() {
    let description = describe(kitchen::configure).await;

    let long = refused(apply(
        &description,
        json!({ "meta": { "keywords": "a".repeat(31) } }),
    ));
    let text = refused(apply(&description, json!({ "meta": "x" })));
    let unknown = refused(apply(&description, json!({ "meta": { "color": "red" } })));

    assert_eq!(
        long,
        [problem(
            "meta.keywords",
            "validation.maxLength",
            json!({ "max": 30 }),
            "save"
        )]
    );
    assert_eq!(text, [save("meta", "validation.type")]);
    assert_eq!(unknown, [save("meta.color", "validation.unknownField")]);
}

#[laravel::test]
async fn ac_ftype_66_a_link_of_the_wrong_shape_is_a_type_problem_and_its_text_has_a_maximum() {
    let description = describe(kitchen::configure).await;

    for link in [
        json!({ "type": "fax", "fax": "123456" }),
        json!({ "type": "url", "url": 5 }),
        json!("https://example.com"),
    ] {
        let problems = refused(apply(&description, json!({ "link": link })));

        assert_eq!(
            problems,
            [problem("link", "validation.type", json!({}), "save")],
            "{link}"
        );
    }
    let long = refused(apply(
        &description,
        json!({ "link": { "type": "url", "url": "https://example.com", "text": "a".repeat(201) } }),
    ));
    assert_eq!(
        long,
        [problem(
            "link",
            "validation.maxLength",
            json!({ "max": 200 }),
            "save"
        )]
    );
}

#[laravel::test]
async fn ac_ftype_11_no_string_anywhere_in_a_document_may_hold_a_control_character() {
    let description = describe(kitchen::configure).await;

    let title = refused(apply(&description, json!({ "title": "a\u{0}b" })));
    let block = refused(apply(
        &description,
        json!({ "blocks": [ { "_uid": U1, "_type": "note", "text": "a\u{7}" } ] }),
    ));

    assert_eq!(title, [save("title", "validation.controlCharacter")]);
    assert_eq!(
        block,
        [save(
            &format!("blocks.{U1}.text"),
            "validation.controlCharacter"
        )]
    );
}

/// The value of `Tree.sections` whose innermost non-empty blocks field is at `level` (`sections`
/// is level 1; each `section` block's `children` is one level deeper) and holds `innermost`, and
/// the path of that field.
fn tree_sections(level: usize, innermost: Value) -> (Value, String) {
    let uid = |level: usize| format!("c0000000-0000-4000-8000-0000000001{level:02}");
    let mut value = json!([innermost]);
    for outer in (1..level).rev() {
        value = json!([
            { "_uid": uid(outer), "_type": "section", "heading": "h", "children": value }
        ]);
    }
    let path = (1..level).fold("sections".to_owned(), |path, outer| {
        format!("{path}.{}.children", uid(outer))
    });
    (value, path)
}

#[laravel::test]
async fn ac_ftype_13_blocks_nest_at_most_eight_levels_deep() {
    let description = describe(recursive::configure).await;
    let write = |sections: Value| {
        description.apply(
            "tree",
            None,
            &doc(json!({ "title": "T", "sections": sections })),
            &TestLookup,
        )
    };
    let note = json!({ "_uid": U1, "_type": "note", "text": "deep" });

    let (nine, nine_path) = tree_sections(9, note.clone());
    // The level-8 field holds a section whose own `children` (level 9) is empty.
    let (eight, _) = tree_sections(
        8,
        json!({ "_uid": U2, "_type": "section", "heading": "", "children": [] }),
    );
    let (eight_note, _) = tree_sections(8, note);

    assert_eq!(nine_path.matches(".children").count(), 8);
    assert_eq!(
        refused(write(nine)),
        [problem(
            &nine_path,
            "validation.nesting",
            json!({ "max": 8 }),
            "save"
        )]
    );
    let applied_eight = applied(write(eight.clone()));
    assert_eq!(applied_eight.document["sections"], eight);
    applied(write(eight_note));
}

/// The document `D` of AC-FTYPE-14: what `apply` stores for its input.
fn references_document(description: &SchemaDescription) -> Fields {
    applied(apply(
        description,
        json!({
            "title": "Refs", "owner": L_PERSON, "friends": [L_PERSON, L_UNKNOWN],
            "cover": A_IMAGE, "gallery": [A_IMAGE2, A_IMAGE3],
            "link": { "type": "page", "leaf": L_KITCHEN },
            "cta": { "type": "url", "url": "https://example.com" },
            "blocks": [ { "_uid": U1, "_type": "box", "items": [
                { "_uid": U2, "_type": "note", "text": "hi", "see": L_KITCHEN }
            ] } ],
            "rows": [ { "_uid": U3, "name": "r", "amount": null, "doc": A_DOC } ]
        }),
    ))
    .document
}

fn leaf(id: &str) -> RefTarget {
    RefTarget::Leaf(LeafId::from_str(id).expect("a UUID"))
}

fn asset(id: &str) -> RefTarget {
    RefTarget::Asset(AssetId::from_str(id).expect("a UUID"))
}

/// A reference whose schema path is `schema`.
fn reference(field: &str, schema: &str, target: RefTarget, via: RefVia) -> Reference {
    Reference {
        field: FieldPath::from(field),
        schema_path: schema.to_owned(),
        target,
        via,
    }
}

/// The working draft of a leaf of the UX fixture on a site.
async fn ux_draft(app: &TestApp, leaf: &str, site: &str) -> Fields {
    let id = LeafId::from_uuid(app.id(leaf)).expect("a fixture id is never nil");
    app.storage()
        .load(id, site, Variant::Draft)
        .await
        .expect("load reads")
        .unwrap_or_else(|| panic!("{leaf} has no working draft on {site}"))
        .document
        .fields
}

#[laravel::test]
async fn ac_ftype_16_the_main_menu_references_its_four_links_in_order() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let description = app.resolve::<SchemaDescription>();
    let draft = ux_draft(&app, "leaf.mainMenu", "demo-en").await;

    let references = description
        .references("menu", &draft)
        .expect("menu is known");

    let expected: Vec<Reference> = ["leaf.home", "leaf.about", "leaf.news", "leaf.contact"]
        .iter()
        .enumerate()
        .map(|(i, target)| {
            reference(
                &format!("items.{}.link", app.id(&format!("uid.menuItem{}", i + 1))),
                "items.link",
                RefTarget::Leaf(LeafId::from_uuid(app.id(target)).expect("never nil")),
                RefVia::Link,
            )
        })
        .collect();
    assert_eq!(references, expected);
}

#[laravel::test]
async fn ac_ftype_15_the_about_page_references_the_contact_page_and_the_hero_image() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let description = app.resolve::<SchemaDescription>();
    let draft = ux_draft(&app, "leaf.about", "demo-en").await;

    let references = description
        .references("page", &draft)
        .expect("page is known");

    let cta = reference(
        &format!("blocks.{}.link", app.id("uid.aboutCta")),
        "blocks.cta.link",
        RefTarget::Leaf(LeafId::from_uuid(app.id("leaf.contact")).expect("never nil")),
        RefVia::Link,
    );
    assert!(references.contains(&cta), "{references:#?}");
    let hero_field = format!("blocks.{}.image", app.id("uid.aboutHero"));
    let hero = AssetId::from_uuid(app.id("asset.heroMountains")).expect("never nil");
    assert!(
        references.iter().any(|reference| {
            reference.field.as_str() == hero_field
                && reference.schema_path == "blocks.hero.image"
                && reference.target == RefTarget::Asset(hero)
        }),
        "{references:#?}"
    );
}

#[laravel::test]
async fn ac_ftype_17_indexed_and_shared_keys_of_article_and_kitchen() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ux = app.resolve::<SchemaDescription>();
    let kitchen = describe(kitchen::configure).await;
    let keys = |keys: Vec<oxleaf::schema::FieldKey<'_>>| {
        keys.into_iter().map(|key| key.key).collect::<Vec<_>>()
    };

    assert_eq!(
        keys(ux.indexed_keys("article")),
        ["published_at", "category"]
    );
    assert_eq!(
        keys(ux.shared_keys("article")),
        ["published_at", "category", "featured", "hero_image"]
    );
    assert_eq!(
        keys(kitchen.indexed_keys("kitchen")),
        ["title", "starts_at", "meta.keywords"]
    );
    assert_eq!(
        keys(kitchen.shared_keys("kitchen")),
        ["starts_at", "meta.score"]
    );
    let document = doc(json!({ "meta": { "keywords": "k" } }));
    assert_eq!(
        kitchen.value_at(&document, "meta.keywords"),
        Some(&json!("k"))
    );
    assert_eq!(kitchen.value_at(&document, "meta.score"), None);
}

#[laravel::test]
async fn ac_ftype_18_title_of_reads_the_title_field_of_the_dutch_drafts() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let description = app.resolve::<SchemaDescription>();
    let hello = ux_draft(&app, "leaf.helloOxleaf", "demo-nl").await;
    let menu = ux_draft(&app, "leaf.mainMenu", "demo-nl").await;

    assert_eq!(description.title_of("article", &hello), "Hallo Oxleaf");
    assert_eq!(description.title_of("menu", &menu), "Hoofdmenu");
}

#[laravel::test]
async fn ac_ftype_14_references_lists_every_target_in_document_order_at_any_depth() {
    let description = describe(kitchen::configure).await;
    let document = references_document(&description);

    let references = description
        .references("kitchen", &document)
        .expect("kitchen is known");

    let top = |field: &str, target: RefTarget, via: RefVia| reference(field, field, target, via);
    assert_eq!(
        references,
        [
            top("owner", leaf(L_PERSON), RefVia::Relation),
            top("friends", leaf(L_PERSON), RefVia::Relation),
            top("friends", leaf(L_UNKNOWN), RefVia::Relation),
            top("cover", asset(A_IMAGE), RefVia::Asset),
            top("gallery", asset(A_IMAGE2), RefVia::Asset),
            top("gallery", asset(A_IMAGE3), RefVia::Asset),
            top("link", leaf(L_KITCHEN), RefVia::Link),
            reference(
                &format!("blocks.{U1}.items.{U2}.see"),
                "blocks.box.items.note.see",
                leaf(L_KITCHEN),
                RefVia::Relation
            ),
            reference(
                &format!("rows.{U3}.doc"),
                "rows.doc",
                asset(A_DOC),
                RefVia::Asset
            ),
        ]
    );
}

#[laravel::test]
async fn ac_ftype_35_publish_problems_of_the_blank_document() {
    let description = describe(kitchen::configure).await;
    let blank = description.blank("kitchen").expect("kitchen is known");

    let problems = as_json(
        &description
            .publish_problems("kitchen", &blank)
            .expect("kitchen is known"),
    );

    assert_eq!(
        problems,
        [
            problem("title", "validation.required", json!({}), "publish"),
            problem("starts_at", "validation.required", json!({}), "publish"),
            problem(
                "tags",
                "validation.minChoices",
                json!({ "min": 1 }),
                "publish"
            ),
            problem("owner", "validation.required", json!({}), "publish"),
            problem(
                "gallery",
                "validation.minItems",
                json!({ "min": 2 }),
                "publish"
            ),
            problem(
                "blocks",
                "blocks.min",
                json!({ "min": 1, "block": null }),
                "publish"
            ),
        ]
    );
}

/// Whether the text is a lowercase hyphenated UUID of version 4 (RFC 9562 variant).
fn lowercase_v4(text: &str) -> bool {
    let shape = text.len() == 36
        && text.char_indices().all(|(index, c)| match index {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_digit() || ('a'..='f').contains(&c),
        });
    shape && uuid_version(text) == 4 && matches!(text.as_bytes()[19], b'8' | b'9' | b'a' | b'b')
}

#[laravel::test]
async fn ac_ftype_54_a_block_without_uid_gets_a_new_lowercase_v4_uid() {
    let description = describe(kitchen::configure).await;

    let written = applied(apply(
        &description,
        json!({ "blocks": [
            { "_type": "note", "text": "a" },
            { "_uid": U1, "_type": "note", "text": "b" }
        ] }),
    ));

    let blocks = written.document["blocks"].as_array().expect("an array");
    let first = blocks[0]["_uid"].as_str().expect("a string");
    assert!(lowercase_v4(first), "{first}");
    assert_ne!(first, U1);
    assert_eq!(blocks[0]["text"], json!("a"));
    assert_eq!(blocks[1]["_uid"], json!(U1));
    assert_eq!(blocks[1]["text"], json!("b"));
    // A second write of the same input draws another identifier.
    let again = applied(apply(
        &description,
        json!({ "blocks": [ { "_type": "note", "text": "a" } ] }),
    ));
    assert_ne!(again.document["blocks"][0]["_uid"], json!(first));
}

#[laravel::test]
async fn ac_ftype_55_a_block_type_the_field_does_not_allow_is_refused_at_the_block() {
    let description = describe(kitchen::configure).await;

    let row = refused(apply(
        &description,
        json!({ "blocks": [ { "_uid": U1, "_type": "row", "name": "x" } ] }),
    ));
    let untyped = refused(apply(
        &description,
        json!({ "blocks": [ { "_uid": U1, "text": "x" } ] }),
    ));

    let block = format!("blocks.{U1}");
    assert_eq!(
        row,
        [problem(
            &block,
            "blocks.notAllowed",
            json!({ "block": "row" }),
            "save"
        )]
    );
    assert_eq!(
        untyped,
        [problem(
            &block,
            "blocks.notAllowed",
            json!({ "block": null }),
            "save"
        )]
    );
}

#[laravel::test]
async fn ac_ftype_56_more_blocks_than_max_are_refused() {
    let description = describe(kitchen::configure).await;
    let notes: Vec<Value> = [U1, U2, U3, U4]
        .iter()
        .map(|uid| json!({ "_uid": uid, "_type": "note", "text": "a", "see": null }))
        .collect();

    let four = refused(apply(&description, json!({ "blocks": notes })));
    let three = applied(apply(&description, json!({ "blocks": notes[..3] })));

    assert_eq!(
        four,
        [problem("blocks", "blocks.max", json!({ "max": 3 }), "save")]
    );
    assert_eq!(three.document["blocks"], json!(notes[..3]));
}

#[laravel::test]
async fn ac_ftype_57_fewer_nested_blocks_than_min_is_a_publish_problem_naming_the_one_block() {
    let description = describe(kitchen::configure).await;

    let applied = applied(apply(
        &description,
        json!({ "blocks": [ { "_uid": U1, "_type": "box", "items": [] } ] }),
    ));
    let problems = as_json(
        &description
            .publish_problems("kitchen", &applied.document)
            .expect("kitchen is known"),
    );

    assert!(
        problems.contains(&problem(
            &format!("blocks.{U1}.items"),
            "blocks.min",
            json!({ "min": 1, "block": "note" }),
            "publish"
        )),
        "{problems:?}"
    );
    // The top-level field holds one block of its minimum of one.
    assert!(problems.iter().all(|problem| problem["path"] != "blocks"));
}

#[laravel::test]
async fn ac_ftype_58_a_nested_value_is_checked_by_its_own_rules_at_its_path() {
    let description = describe(kitchen::configure).await;

    let problems = refused(apply(
        &description,
        json!({ "blocks": [ { "_uid": U1, "_type": "box", "items": [
            { "_uid": U2, "_type": "note", "text": "12345678901" }
        ] } ] }),
    ));

    assert_eq!(
        problems,
        [problem(
            &format!("blocks.{U1}.items.{U2}.text"),
            "validation.maxLength",
            json!({ "max": 10 }),
            "save"
        )]
    );
}

#[laravel::test]
async fn ac_ftype_59_a_uid_used_twice_or_not_a_uuid_is_refused() {
    let description = describe(kitchen::configure).await;

    let twice = refused(apply(
        &description,
        json!({
            "blocks": [ { "_uid": U1, "_type": "note", "text": "a" } ],
            "rows": [ { "_uid": U1, "name": "r" } ]
        }),
    ));
    let malformed = refused(apply(
        &description,
        json!({ "blocks": [ { "_uid": "not-a-uuid", "_type": "note", "text": "a" } ] }),
    ));

    assert_eq!(twice, [save(&format!("rows.{U1}"), "validation.uid")]);
    assert_eq!(malformed, [save("blocks", "validation.uid")]);
}

#[laravel::test]
async fn ac_ftype_60_unknown_keys_of_a_stored_block_are_carried_over_and_refused_as_input() {
    let description = describe(kitchen::configure).await;
    let stored = doc(json!({
        "blocks": [ { "_uid": U1, "_type": "note", "text": "a", "old_color": "red" } ]
    }));

    let kept = applied(apply_to(
        &description,
        &stored,
        json!({ "blocks": [ { "_uid": U1, "_type": "note", "text": "b" } ] }),
    ));
    let named = refused(apply_to(
        &description,
        &stored,
        json!({ "blocks": [ { "_uid": U1, "_type": "note", "text": "b", "old_color": "blue" } ] }),
    ));

    let block = &kept.document["blocks"][0];
    assert_eq!(block["text"], json!("b"));
    assert_eq!(block["old_color"], json!("red"));
    assert_eq!(
        named,
        [save(
            &format!("blocks.{U1}.old_color"),
            "validation.unknownField"
        )]
    );
}

#[laravel::test]
async fn ac_ftype_61_a_block_of_an_unknown_type_is_left_out_of_the_read_form_but_stays_stored() {
    let description = describe(kitchen::configure).await;
    let blocks = json!([
        { "_uid": U1, "_type": "gone", "x": 1 },
        { "_uid": U2, "_type": "note", "text": "a" }
    ]);
    let stored = doc(json!({ "blocks": blocks }));

    let read = description
        .read("kitchen", &stored)
        .expect("kitchen is known");
    let applied = applied(apply_to(&description, &stored, json!({ "title": "T" })));

    assert_eq!(
        read["blocks"],
        json!([ { "_uid": U2, "_type": "note", "text": "a", "see": null } ])
    );
    assert_eq!(applied.document["blocks"], blocks);
    assert_eq!(applied.document["title"], json!("T"));
}

#[laravel::test]
async fn ac_ftype_62_the_typed_read_of_nested_blocks_has_their_uids_and_values() {
    let description = describe(kitchen::configure).await;
    let document = references_document(&description);

    let kitchen = Kitchen::from_fields(&document);

    assert_eq!(kitchen.blocks.len(), 1);
    assert_eq!(kitchen.blocks[0].uid.to_string(), U1);
    let KBlock::Box(boxed) = &kitchen.blocks[0].value else {
        panic!("the block is a box");
    };
    assert_eq!(boxed.items[0].uid.to_string(), U2);
    let InnerBlock::Note(note) = &boxed.items[0].value;
    assert_eq!(note.text, "hi");
    assert_eq!(
        note.see.as_ref().map(|rel| rel.id().to_string()).as_deref(),
        Some(L_KITCHEN)
    );
}

#[laravel::test]
async fn ac_ftype_64_a_list_item_gets_a_uid_and_its_fields_are_checked_at_their_paths() {
    let description = describe(kitchen::configure).await;

    let applied = applied(apply(&description, json!({ "rows": [ { "name": "" } ] })));
    let rows = applied.document["rows"].as_array().expect("an array");
    let uid = rows[0]["_uid"].as_str().expect("a generated `_uid`");
    let publish = as_json(
        &description
            .publish_problems("kitchen", &applied.document)
            .expect("kitchen is known"),
    );
    let three = refused(apply(
        &description,
        json!({ "rows": [ { "name": "a" }, { "name": "b" }, { "name": "c" } ] }),
    ));

    assert!(lowercase_v4(uid), "{uid}");
    assert_eq!(
        rows[0],
        json!({ "_uid": uid, "name": "", "amount": null, "doc": null })
    );
    assert!(
        publish.contains(&problem(
            &format!("rows.{uid}.name"),
            "validation.required",
            json!({}),
            "publish"
        )),
        "{publish:?}"
    );
    assert_eq!(
        three,
        [problem("rows", "blocks.max", json!({ "max": 2 }), "save")]
    );
}

#[laravel::test]
async fn ac_ftype_65_applying_the_read_form_of_a_document_with_blocks_and_rows_changes_nothing() {
    let description = describe(kitchen::configure).await;
    let document = references_document(&description);
    let read = description
        .read("kitchen", &document)
        .expect("kitchen is known");

    let applied = applied(description.apply("kitchen", Some(&document), &read, &TestLookup));

    assert_eq!(applied.document, document);
    assert_eq!(applied.changed, Vec::<String>::new());
}

#[laravel::test]
async fn the_document_functions_refuse_an_unknown_content_type() {
    let description = describe(kitchen::configure).await;
    let unknown = || Err(SchemaError::UnknownContentType("nope".to_owned()));

    assert_eq!(description.blank("nope"), unknown());
    assert_eq!(description.read("nope", &Fields::new()), unknown());
    assert_eq!(
        description.same("nope", &Fields::new(), &Fields::new()),
        unknown().map(|_: Fields| false)
    );
    // These never fail.
    assert_eq!(description.title_of("nope", &Fields::new()), "");
    assert!(description.indexed_keys("nope").is_empty());
    assert!(description.shared_keys("nope").is_empty());
}

#[laravel::test]
async fn blank_includes_the_implicit_title_field() {
    let description = describe(kitchen::configure).await;

    let blank = description.blank("person").expect("person is known");

    assert_eq!(
        Value::Object(blank.clone()),
        json!({ "title": "", "bio": "" })
    );
    assert_eq!(keys(&blank), ["title", "bio"]);
}

#[laravel::test]
async fn read_returns_readable_values_in_their_canonical_shape() {
    let description = describe(kitchen::configure).await;
    let stored = doc(json!({
        "title": "  Soup  ", "notes": "a\r\nb", "minutes": 5.0, "stars": 99, "ratio": 1,
        "starts_at": "2026-12-03T10:15:30.750+01:00", "day": "2026-02-28",
        "contact": " not an email ", "mode": "slow", "level": "high",
        "tags": ["blue", "red", "blue", "purple", 7],
        "owner": L_PERSON.to_uppercase(), "friends": [L_PERSON, "x", L_PERSON, null, L_UNKNOWN],
        "any": L_KITCHEN, "cover": A_DOC, "gallery": [A_IMAGE, A_IMAGE2, A_IMAGE3, A_IMAGE4],
        "cta": { "type": "email", "email": " hi@example.com ", "url": "https://example.com" },
        "link": { "type": "page", "leaf": L_KITCHEN.to_uppercase(), "text": "", "new_tab": true },
        "legacy": "kept in storage only"
    }));

    let read = description
        .read("kitchen", &stored)
        .expect("kitchen is known");

    // Rules that are not about shape are not applied: lengths, ranges, counts, formats.
    assert_eq!(read["title"], json!("  Soup  "));
    assert_eq!(read["notes"], json!("a\r\nb"));
    assert_eq!(read["stars"], json!(99));
    assert_eq!(read["contact"], json!(" not an email "));
    assert_eq!(
        read["gallery"],
        json!([A_IMAGE, A_IMAGE2, A_IMAGE3, A_IMAGE4])
    );
    assert_eq!(read["cover"], json!(A_DOC));
    assert_eq!(
        read["cta"],
        json!({ "type": "email", "email": "hi@example.com", "text": null })
    );
    // Shapes are canonical.
    assert_eq!(read["minutes"], json!(5));
    assert_eq!(read["ratio"], json!(1.0));
    assert_eq!(read["starts_at"], json!("2026-12-03T09:15:30Z"));
    assert_eq!(read["day"], json!("2026-02-28"));
    assert_eq!(read["tags"], json!(["red", "blue"]));
    assert_eq!(read["owner"], json!(L_PERSON));
    assert_eq!(read["friends"], json!([L_PERSON, L_PERSON, L_UNKNOWN]));
    assert_eq!(
        read["link"],
        json!({ "type": "page", "leaf": L_KITCHEN, "new_tab": true, "text": null })
    );
    assert!(!read.contains_key("legacy"));
    assert_eq!(keys(&read), KITCHEN_FIELDS);
}

#[laravel::test]
async fn read_keeps_blocks_and_items_by_rule_5_and_reads_their_fields() {
    let description = describe(kitchen::configure).await;
    let stored = doc(json!({
        "blocks": [
            "not an object",
            { "_type": "note", "text": "no uid" },
            { "_uid": "not-a-uuid", "_type": "note", "text": "bad uid" },
            { "_uid": U1, "_type": "gone", "text": "unknown type" },
            { "_uid": U2, "text": "no type" },
            { "_uid": U3, "_type": 5, "text": "type not a string" },
            { "_uid": U4.to_uppercase(), "_type": "box", "old_color": "red", "items": [
                { "_uid": U5, "_type": "box", "items": [] },
                { "_uid": U6, "_type": "note", "text": 12, "see": L_KITCHEN, "extra": 1 }
            ] }
        ],
        "meta": { "keywords": "k", "score": 7.0, "color": "red" },
        "rows": [
            { "name": "no uid" },
            [],
            { "_uid": U1, "name": "r", "amount": 2, "doc": A_DOC, "old": true }
        ]
    }));

    let read = description
        .read("kitchen", &stored)
        .expect("kitchen is known");

    // `box` is not allowed inside a box: only `note` is.
    assert_eq!(
        read["blocks"],
        json!([
            { "_uid": U4, "_type": "box", "items": [
                { "_uid": U6, "_type": "note", "text": "", "see": L_KITCHEN }
            ] }
        ])
    );
    assert_eq!(read["meta"], json!({ "keywords": "k", "score": 7 }));
    assert_eq!(
        read["rows"],
        json!([ { "_uid": U1, "name": "r", "amount": 2.0, "doc": A_DOC } ])
    );
    // The read form reads as itself.
    assert_eq!(
        description
            .read("kitchen", &read)
            .expect("kitchen is known"),
        read
    );
}

#[laravel::test]
async fn same_compares_the_read_forms_of_two_stored_documents() {
    let description = describe(kitchen::configure).await;
    let a = doc(json!({ "title": "Soup", "legacy": 1, "tags": ["blue", "red"] }));
    // The read form of `a` with its keys in reverse order.
    let b: Fields = description
        .read("kitchen", &a)
        .expect("kitchen is known")
        .into_iter()
        .rev()
        .collect();
    assert_eq!(b.keys().next().map(String::as_str), Some("rows"));
    let c = doc(json!({ "title": "Stew" }));

    assert_eq!(description.same("kitchen", &a, &b), Ok(true));
    assert_eq!(description.same("kitchen", &b, &a), Ok(true));
    assert_eq!(description.same("kitchen", &a, &c), Ok(false));
    // A field added after the document was stored reads as its default.
    assert_eq!(
        description.same("kitchen", &Fields::new(), &doc(kitchen_blank())),
        Ok(true)
    );
    // Equality ignores key order inside nested objects too.
    let meta_forward = doc(json!({ "meta": { "keywords": "k", "score": 1 } }));
    let meta_backward = doc(json!({ "meta": { "score": 1, "keywords": "k" } }));
    assert_eq!(
        description.same("kitchen", &meta_forward, &meta_backward),
        Ok(true)
    );
}

#[laravel::test]
async fn title_of_is_the_read_form_of_the_title_field() {
    let description = describe(kitchen::configure).await;

    assert_eq!(
        description.title_of("kitchen", &doc(json!({ "title": " Soup " }))),
        " Soup "
    );
    assert_eq!(
        description.title_of("kitchen", &doc(json!({ "title": 5 }))),
        ""
    );
    assert_eq!(description.title_of("kitchen", &Fields::new()), "");
    // `person` has the implicit title field.
    assert_eq!(
        description.title_of("person", &doc(json!({ "title": "Ada", "bio": "b" }))),
        "Ada"
    );
    assert_eq!(
        description.title_of("nope", &doc(json!({ "title": "x" }))),
        ""
    );
}

#[laravel::test]
async fn title_of_follows_a_declared_title_field() {
    let description = describe(titled::configure).await;

    assert_eq!(
        description.title_of(
            "book",
            &doc(json!({ "name": "Dune", "title": "not this one" }))
        ),
        "Dune"
    );
}

#[laravel::test]
async fn indexed_and_shared_keys_go_through_embedded_structs_only() {
    let description = describe(kitchen::configure).await;
    let listed = |keys: Vec<oxleaf::schema::FieldKey<'_>>| {
        keys.iter()
            .map(|key| (key.key.clone(), key.field.handle.clone()))
            .collect::<Vec<_>>()
    };
    let pairs = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(key, handle)| ((*key).to_owned(), (*handle).to_owned()))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        listed(description.indexed_keys("kitchen")),
        pairs(&[
            ("title", "title"),
            ("starts_at", "starts_at"),
            ("meta.keywords", "keywords")
        ])
    );
    assert_eq!(
        listed(description.shared_keys("kitchen")),
        pairs(&[("starts_at", "starts_at"), ("meta.score", "score")])
    );
    assert!(description.indexed_keys("person").is_empty());
    assert!(description.shared_keys("person").is_empty());
}

#[laravel::test]
async fn value_at_follows_a_key_through_objects() {
    let description = describe(kitchen::configure).await;
    let document = doc(json!({ "meta": { "keywords": "k" }, "title": "T", "notes": [] }));

    assert_eq!(
        description.value_at(&document, "meta.keywords"),
        Some(&json!("k"))
    );
    assert_eq!(description.value_at(&document, "meta.score"), None);
    assert_eq!(description.value_at(&document, "title"), Some(&json!("T")));
    assert_eq!(
        description.value_at(&document, "meta"),
        Some(&json!({ "keywords": "k" }))
    );
    assert_eq!(description.value_at(&document, "title.x"), None);
    assert_eq!(description.value_at(&document, "notes.0"), None);
    assert_eq!(description.value_at(&document, "seo.no_index"), None);
}

#[laravel::test]
async fn the_typed_read_is_the_typed_value_of_the_read_form() {
    let description = describe(kitchen::configure).await;
    let documents = [
        json!({}),
        json!({
            "title": 5, "minutes": "x", "stars": null, "flag": "yes", "mode": "warp",
            "tags": "red", "owner": 12, "meta": [], "rows": {}, "body": "text"
        }),
        json!({
            "title": "Soup", "notes": "a\r\nb", "minutes": 61.0, "stars": 2, "ratio": 1,
            "flag": true, "starts_at": "2026-12-03T10:15:30.750+01:00",
            "day": "2026-02-30", "contact": " x ", "mode": "slow", "level": "low",
            "tags": ["blue", "red", "blue", "purple"],
            "owner": L_PERSON.to_uppercase(), "friends": [L_PERSON, 7, L_PERSON],
            "any": "nope", "cover": A_IMAGE.to_uppercase(), "gallery": [A_IMAGE, {}, A_DOC],
            "cta": { "type": "url", "url": " https://example.com ", "email": "x@y.z" },
            "link": { "type": "phone", "phone": "  ", "text": "Call" },
            "body": { "type": "doc", "content": [ { "type": "paragraph", "content": [
                { "type": "text", "text": "Hi" } ] } ] },
            "blocks": [
                { "_uid": U1.to_uppercase(), "_type": "note", "text": "a", "see": L_KITCHEN },
                { "_uid": U2, "_type": "gone" },
                { "_uid": U3, "_type": "box", "items": [
                    { "_uid": U4, "_type": "note", "text": "b", "see": "x" },
                    { "_uid": U5, "_type": "box", "items": [] }
                ] }
            ],
            "meta": { "keywords": 1, "score": 9_007_199_254_740_992_u64 },
            "rows": [ { "_uid": U6, "name": "r", "amount": 3, "doc": A_DOC }, { "name": "x" } ],
            "legacy": true
        }),
        json!({ "starts_at": "2026-12-03 10:15:30Z", "day": "2026-02-28", "tags": [] }),
    ];

    for document in documents {
        let stored = doc(document);
        let read = description
            .read("kitchen", &stored)
            .expect("kitchen is known");
        let typed = Kitchen::from_fields(&stored);

        assert_eq!(
            Value::Object(typed.to_fields()),
            Value::Object(read.clone()),
            "the typed read of {}",
            Value::Object(stored)
        );
        assert_eq!(
            Value::Object(Kitchen::from_fields(&read).to_fields()),
            Value::Object(read)
        );
    }

    // `to_fields` writes canonical shapes itself, so look at the typed values directly too.
    let typed = Kitchen::from_fields(&doc(json!({
        "tags": ["blue", "red", "blue", "purple"],
        "starts_at": "2026-12-03T10:15:30.750+01:00",
        "friends": [L_PERSON, 7, L_PERSON.to_uppercase()],
        "link": { "type": "url", "url": " https://example.com/a ", "text": "" }
    })));
    assert_eq!(typed.tags, [Tag::Red, Tag::Blue]);
    assert_eq!(
        typed.starts_at.map(|time| time.to_string()).as_deref(),
        Some("2026-12-03T09:15:30Z")
    );
    assert_eq!(typed.friends.len(), 2);
    assert_eq!(
        typed.link,
        Some(oxleaf::schema::Link::Url {
            url: "https://example.com/a".to_owned(),
            new_tab: false,
            text: None
        })
    );
}

#[laravel::test]
async fn a_typed_read_never_fails_and_agrees_with_the_read_form_for_any_value() {
    let description = describe(kitchen::configure).await;
    let values = [
        json!(null),
        json!(true),
        json!(-1.5),
        json!(3),
        json!(u64::MAX),
        json!("x"),
        json!(L_PERSON),
        json!([]),
        json!([null, [], {}, U1, "red"]),
        json!({}),
        json!({ "_uid": U1, "_type": "box", "items": { "_uid": U2 } }),
        json!({ "type": "doc", "content": "x" }),
        json!({ "type": "url", "url": "https://example.com" }),
    ];
    for value in values {
        // Every field of both content types holds the same value.
        let stored: Fields = KITCHEN_FIELDS
            .iter()
            .chain(["bio"].iter())
            .map(|handle| ((*handle).to_owned(), value.clone()))
            .collect();

        let kitchen = description
            .read("kitchen", &stored)
            .expect("kitchen is known");
        assert_eq!(
            Value::Object(Kitchen::from_fields(&stored).to_fields()),
            Value::Object(kitchen),
            "every field holds {value}"
        );
        // The implicit title field is not a member of the struct.
        let mut person = description
            .read("person", &stored)
            .expect("person is known");
        person.shift_remove("title");
        assert_eq!(Person::from_fields(&stored).to_fields(), person, "{value}");
    }
}

#[test]
fn a_field_path_reads_and_writes_its_string_form() {
    let block = format!("blocks.{U1}.link");
    for text in [
        "",
        "title",
        "seo.meta_title",
        block.as_str(),
        "@slug",
        "focal_point.x",
    ] {
        let path = FieldPath::from_str(text).expect("every string is a path");

        assert_eq!(path.to_string(), text);
        assert_eq!(
            serde_json::to_value(&path).expect("serializable"),
            json!(text)
        );
        assert_eq!(
            serde_json::from_value::<FieldPath>(json!(text)).expect("deserializable"),
            path
        );
    }

    assert_eq!(FieldPath::root().to_string(), "");
    assert_eq!(FieldPath::root().segments().count(), 0);
    let nested = FieldPath::root().child("blocks").child(U1).child("link");
    assert_eq!(nested.to_string(), block);
    assert_eq!(
        nested.segments().collect::<Vec<_>>(),
        ["blocks", U1, "link"]
    );
    assert!(serde_json::from_value::<FieldPath>(json!(5)).is_err());
}

#[test]
fn a_problem_serializes_to_exactly_path_key_args_and_tier() {
    let problem = Problem {
        path: FieldPath::from("summary"),
        key: "validation.maxLength".to_owned(),
        args: doc(json!({ "max": 300 })),
        tier: Tier::Save,
    };
    let json = json!({ "path": "summary", "key": "validation.maxLength", "args": { "max": 300 }, "tier": "save" });

    assert_eq!(serde_json::to_value(&problem).expect("serializable"), json);
    assert_eq!(
        serde_json::to_string(&problem).expect("serializable"),
        r#"{"path":"summary","key":"validation.maxLength","args":{"max":300},"tier":"save"}"#
    );
    assert_eq!(
        serde_json::from_value::<Problem>(json).expect("deserializable"),
        problem
    );

    let publish = Problem::new(FieldPath::from("blocks"), "blocks.min", Tier::Publish)
        .with("min", 1_u32)
        .with("block", None::<&str>);
    assert_eq!(
        serde_json::to_value(&publish).expect("serializable"),
        json!({ "path": "blocks", "key": "blocks.min", "args": { "min": 1, "block": null }, "tier": "publish" })
    );
    assert_eq!(
        serde_json::to_value(Tier::Publish).expect("serializable"),
        json!("publish")
    );
    assert_eq!(Tier::Save.wire(), "save");
}

#[test]
fn the_test_lookup_answers_as_section_13_1_says() {
    let leaf = |id: &str| {
        TestLookup
            .leaf(LeafId::from_str(id).expect("a UUID"))
            .map(|facts| facts.content_type)
    };
    let asset = |id: &str| {
        TestLookup
            .asset(oxleaf::id::AssetId::from_str(id).expect("a UUID"))
            .map(|facts| facts.kind)
    };

    assert_eq!(leaf(L_PERSON).as_deref(), Some("person"));
    assert_eq!(leaf(L_KITCHEN).as_deref(), Some("kitchen"));
    assert_eq!(leaf(L_UNKNOWN), None);
    for image in [A_IMAGE, A_IMAGE2, A_IMAGE3, A_IMAGE4] {
        assert_eq!(asset(image), Some(oxleaf::schema::AssetKind::Image));
    }
    assert_eq!(asset(A_DOC), Some(oxleaf::schema::AssetKind::Document));
    assert_eq!(asset(L_PERSON), None);
    for (index, uid) in [U1, U2, U3, U4, U5, U6].into_iter().enumerate() {
        let parsed = uuid_version(uid);
        assert_eq!(parsed, 4, "{uid}");
        assert!(uid.ends_with(&format!("{}", index + 1)));
    }
}

/// The version digit of a hyphenated UUID.
fn uuid_version(text: &str) -> u32 {
    text.chars()
        .nth(14)
        .and_then(|digit| digit.to_digit(16))
        .expect("a hyphenated UUID")
}

#[laravel::test]
async fn apply_problems_and_publish_problems_refuse_an_unknown_content_type() {
    let description = describe(kitchen::configure).await;
    let unknown = SchemaError::UnknownContentType("nope".to_owned());

    assert_eq!(
        description.apply("nope", None, &Fields::new(), &TestLookup),
        Err(ApplyError::Schema(unknown.clone()))
    );
    assert_eq!(
        description.problems("nope", &Fields::new(), &TestLookup),
        Err(unknown.clone())
    );
    assert_eq!(
        description.publish_problems("nope", &Fields::new()),
        Err(unknown)
    );
}

#[laravel::test]
async fn problems_checks_a_stored_document_at_both_tiers_in_document_order() {
    let description = describe(kitchen::configure).await;
    // Stored outside `apply` (a content migration could write it): readable, but it breaks
    // rules that are not about shape, and its required fields are empty.
    let stored = doc(json!({
        "title": "123456789012345678901",
        "notes": "a\u{7}",
        "minutes": 99,
        "ratio": 0.5,
        "contact": "   ",
        "tags": [],
        "meta": { "keywords": "a".repeat(31), "score": 1, "color": "red" },
        "legacy": true
    }));

    let problems = as_json(
        &description
            .problems("kitchen", &stored, &TestLookup)
            .expect("kitchen is known"),
    );
    let publish = as_json(
        &description
            .publish_problems("kitchen", &stored)
            .expect("kitchen is known"),
    );

    // The rules of relation, asset, blocks and list fields are not looked at here.
    let scalar = |problems: &[Value]| -> Vec<Value> {
        problems
            .iter()
            .filter(|problem| {
                !["gallery", "blocks", "rows", "cta", "link", "body"]
                    .contains(&problem["path"].as_str().expect("a path"))
            })
            .cloned()
            .collect()
    };
    assert_eq!(
        scalar(&problems),
        [
            problem(
                "title",
                "validation.maxLength",
                json!({ "max": 20 }),
                "save"
            ),
            save("notes", "validation.controlCharacter"),
            problem(
                "minutes",
                "validation.intRange",
                json!({ "min": 1, "max": 60 }),
                "save"
            ),
            problem("starts_at", "validation.required", json!({}), "publish"),
            problem(
                "tags",
                "validation.minChoices",
                json!({ "min": 1 }),
                "publish"
            ),
            problem("owner", "validation.required", json!({}), "publish"),
            problem(
                "meta.keywords",
                "validation.maxLength",
                json!({ "max": 30 }),
                "save"
            ),
        ]
    );
    // The publish tier alone is the publish part of both tiers, in the same order; unknown keys
    // of the stored document and of its embedded struct are no problem.
    let publish_part: Vec<Value> = problems
        .iter()
        .filter(|problem| problem["tier"] == "publish")
        .cloned()
        .collect();
    assert_eq!(publish, publish_part);
    assert!(
        problems
            .iter()
            .all(|problem| problem["key"] != "validation.unknownField")
    );
    // A valid document has no problem at the scalar fields.
    let valid = applied(apply(
        &description,
        json!({ "title": "Soup", "starts_at": "2026-12-03T09:15:30Z", "tags": ["red"], "owner": L_PERSON }),
    ));
    let none = as_json(
        &description
            .problems("kitchen", &valid.document, &TestLookup)
            .expect("kitchen is known"),
    );
    assert_eq!(scalar(&none), Vec::<Value>::new());
}

#[laravel::test]
async fn a_required_collection_that_is_empty_reports_only_required() {
    // `Kitchen` with `tags` required (it keeps `min = 1`): read from the canonical JSON form.
    let kitchen = describe(kitchen::configure).await;
    let mut json = kitchen.to_value();
    let fields = json["content_types"]
        .as_array_mut()
        .and_then(|types| types.iter_mut().find(|t| t["handle"] == "kitchen"))
        .and_then(|kitchen| kitchen["fields"].as_array_mut())
        .expect("kitchen has fields");
    let tags = fields
        .iter_mut()
        .find(|field| field["handle"] == "tags")
        .expect("tags is a field");
    tags["required"] = json!(true);
    let description =
        SchemaDescription::from_json(&json.to_string()).expect("the changed description reads");

    let empty = as_json(
        &description
            .publish_problems("kitchen", &doc(json!({ "tags": [] })))
            .expect("kitchen is known"),
    );
    let one = as_json(
        &description
            .publish_problems("kitchen", &doc(json!({ "tags": ["red"] })))
            .expect("kitchen is known"),
    );

    let at_tags = |problems: &[Value]| -> Vec<Value> {
        problems
            .iter()
            .filter(|problem| problem["path"] == "tags")
            .cloned()
            .collect()
    };
    assert_eq!(
        at_tags(&empty),
        [problem("tags", "validation.required", json!({}), "publish")]
    );
    assert_eq!(at_tags(&one), Vec::<Value>::new());
}

#[laravel::test]
async fn a_field_the_input_does_not_name_keeps_its_stored_value_unchecked() {
    let description = describe(kitchen::configure).await;
    // `title` breaks its maximum and `minutes` is unreadable; `stars` is missing.
    let stored = doc(json!({ "title": "123456789012345678901", "minutes": "x", "legacy": [1] }));

    let applied = applied(apply_to(&description, &stored, json!({ "notes": "n" })));

    assert_eq!(applied.document["title"], json!("123456789012345678901"));
    assert_eq!(applied.document["minutes"], json!("x"));
    assert_eq!(applied.document["legacy"], json!([1]));
    // A field the document has no value for gets its default.
    assert_eq!(applied.document["stars"], json!(3));
    assert_eq!(
        applied.document["meta"],
        json!({ "keywords": "", "score": null })
    );
    assert_eq!(applied.changed, ["notes"]);
}

#[laravel::test]
async fn changed_compares_with_the_read_form_of_the_stored_value() {
    let description = describe(kitchen::configure).await;
    let stored = doc(json!({ "title": "Soup", "minutes": 5, "tags": ["blue", "red"] }));

    // Equal to the read forms: `5.0` is `5`, the missing `stars` reads as 3, `notes` as "".
    let same = applied(apply_to(
        &description,
        &stored,
        json!({ "title": "Soup", "minutes": 5.0, "stars": 3, "notes": "", "tags": ["red", "blue"] }),
    ));
    let different = applied(apply_to(
        &description,
        &stored,
        json!({ "flag": true, "title": "Stew", "meta": { "score": 2 } }),
    ));

    assert_eq!(same.changed, Vec::<String>::new());
    assert_eq!(same.document["stars"], json!(3));
    // In the description's order, not the input's.
    assert_eq!(different.changed, ["title", "flag", "meta"]);
}

#[laravel::test]
async fn applying_the_read_form_of_the_result_changes_nothing() {
    let description = describe(kitchen::configure).await;
    let first = applied(apply(
        &description,
        json!({
            "title": "  Soup ", "notes": "a\r\nb\rc", "minutes": 5.0, "stars": 2, "ratio": 1,
            "flag": true, "starts_at": "2026-12-03t10:15:30.750+01:00", "day": "2026-02-28",
            "contact": " ada@oxleaf.test ", "mode": "slow", "level": "high",
            "tags": ["blue", "red", "blue"], "meta": { "keywords": "k", "score": 7.0 }
        }),
    ))
    .document;
    let read = description
        .read("kitchen", &first)
        .expect("kitchen is known");

    let second = applied(description.apply("kitchen", Some(&first), &read, &TestLookup));

    assert_eq!(second.document, first);
    assert_eq!(second.changed, Vec::<String>::new());
    assert_eq!(first["ratio"], json!(1.0));
    assert_eq!(first["minutes"], json!(5));
    assert_eq!(first["meta"], json!({ "keywords": "k", "score": 7 }));
    assert_eq!(first["starts_at"], json!("2026-12-03T09:15:30Z"));
}

#[laravel::test]
async fn an_embedded_struct_merges_into_the_stored_object() {
    let description = describe(kitchen::configure).await;
    let stored = doc(json!({ "meta": { "keywords": "k", "score": 4, "color": "red" } }));

    let partial = applied(apply_to(
        &description,
        &stored,
        json!({ "meta": { "score": 5 } }),
    ));
    let null = applied(apply_to(&description, &stored, json!({ "meta": null })));
    let fresh = applied(apply(
        &description,
        json!({ "meta": { "keywords": "new" } }),
    ));

    // A missing key keeps its stored value; an unknown stored key stays (as at the top level).
    assert_eq!(
        partial.document["meta"],
        json!({ "keywords": "k", "score": 5, "color": "red" })
    );
    assert_eq!(partial.changed, ["meta"]);
    // `null`: every field at its default.
    assert_eq!(
        null.document["meta"],
        json!({ "keywords": "", "score": null, "color": "red" })
    );
    // A new document: a missing key gets its default.
    assert_eq!(
        fresh.document["meta"],
        json!({ "keywords": "new", "score": null })
    );
}

#[laravel::test]
async fn the_rules_of_one_value_come_in_the_order_of_its_subsection() {
    let description = describe(kitchen::configure).await;

    let text = refused(apply(
        &description,
        json!({ "title": format!("a\nb\u{7}{}", "c".repeat(20)) }),
    ));
    let tags = refused(apply(
        &description,
        json!({ "tags": ["red", "green", "blue", "purple", 7] }),
    ));
    let wrong_type = refused(apply(
        &description,
        json!({ "tags": "red", "contact": 5, "mode": 1, "day": true, "stars": "x", "ratio": "1" }),
    ));

    assert_eq!(
        text,
        [
            save("title", "validation.singleLine"),
            problem(
                "title",
                "validation.maxLength",
                json!({ "max": 20 }),
                "save"
            ),
            save("title", "validation.controlCharacter"),
        ]
    );
    assert_eq!(
        tags,
        [
            save("tags", "validation.option"),
            problem("tags", "validation.maxChoices", json!({ "max": 2 }), "save"),
        ]
    );
    // A value of the wrong JSON type gets the one key its field type names for it.
    assert_eq!(
        wrong_type,
        [
            problem(
                "stars",
                "validation.intRange",
                json!({ "min": 1, "max": 5 }),
                "save"
            ),
            problem(
                "ratio",
                "validation.numberRange",
                json!({ "min": 0.0, "max": 1.0 }),
                "save"
            ),
            save("day", "validation.date"),
            save("contact", "validation.type"),
            save("mode", "validation.option"),
            save("tags", "validation.type"),
        ]
    );
}

#[laravel::test]
async fn the_string_rule_covers_every_string_an_input_value_carries() {
    let description = describe(kitchen::configure).await;

    // Tab, line feed and carriage return are allowed where the field type allows them.
    let notes = applied(apply(&description, json!({ "notes": "a\tb\nc\r\nd" })));
    assert_eq!(notes.document["notes"], json!("a\tb\nc\nd"));

    for (input, expected) in [
        (
            json!({ "meta": { "keywords": "k\u{0}" } }),
            vec![save("meta.keywords", "validation.controlCharacter")],
        ),
        (
            json!({ "notes": "\u{7F}" }),
            vec![save("notes", "validation.controlCharacter")],
        ),
        (
            json!({ "contact": "ada\u{1}@oxleaf.test" }),
            vec![
                save("contact", "validation.email"),
                save("contact", "validation.controlCharacter"),
            ],
        ),
        (
            json!({ "level": "low\u{B}" }),
            vec![
                save("level", "validation.option"),
                save("level", "validation.controlCharacter"),
            ],
        ),
        (
            json!({ "tags": ["red", "x\u{C}", "y\u{1F}"] }),
            vec![
                save("tags", "validation.option"),
                save("tags", "validation.controlCharacter"),
            ],
        ),
        (
            json!({ "starts_at": "2026-12-03T09:15:30Z\u{8}" }),
            vec![
                save("starts_at", "validation.dateTime"),
                save("starts_at", "validation.controlCharacter"),
            ],
        ),
    ] {
        assert_eq!(
            refused(apply(&description, input.clone())),
            expected,
            "{input}"
        );
    }
}

#[laravel::test]
async fn the_document_size_limit_is_exact() {
    let description = describe(kitchen::configure).await;
    let blank = applied(apply(&description, json!({}))).document;
    let base = serde_json::to_string(&blank).expect("serializable").len();
    let at_limit = 1_048_576 - base;

    let fits = applied(apply(
        &description,
        json!({ "notes": "a".repeat(at_limit) }),
    ));
    let too_large = refused(apply(
        &description,
        json!({ "notes": "a".repeat(at_limit + 1) }),
    ));

    assert_eq!(
        serde_json::to_string(&fits.document)
            .expect("serializable")
            .len(),
        1_048_576
    );
    assert_eq!(
        too_large,
        [problem(
            "",
            "validation.documentTooLarge",
            json!({ "max_bytes": 1_048_576 }),
            "save"
        )]
    );
    // The stored document counts with its unknown keys.
    let mut stored = blank.clone();
    stored.insert("legacy".to_owned(), json!("b".repeat(at_limit)));
    assert_eq!(
        located(&refused(apply_to(
            &description,
            &stored,
            json!({ "title": "T" })
        ))),
        pairs(&[("", "validation.documentTooLarge")])
    );
}

/// `Kitchen`'s description read back from its canonical JSON form after `change` was made to the
/// field `handle` of `kitchen`.
async fn changed_kitchen(handle: &str, change: impl FnOnce(&mut Value)) -> SchemaDescription {
    let kitchen = describe(kitchen::configure).await;
    let mut json = kitchen.to_value();
    let field = json["content_types"]
        .as_array_mut()
        .and_then(|types| types.iter_mut().find(|t| t["handle"] == "kitchen"))
        .and_then(|kitchen| kitchen["fields"].as_array_mut())
        .and_then(|fields| fields.iter_mut().find(|field| field["handle"] == handle))
        .expect("the field exists");
    change(field);
    SchemaDescription::from_json(&json.to_string()).expect("the changed description reads")
}

#[laravel::test]
async fn reference_fields_take_null_as_their_empty_value_and_refuse_other_shapes() {
    let description = describe(kitchen::configure).await;

    let empty = applied(apply(
        &description,
        json!({ "owner": null, "friends": null, "any": null, "cover": null, "gallery": null, "cta": null, "link": null }),
    ))
    .document;

    for (handle, value) in [
        ("owner", Value::Null),
        ("friends", json!([])),
        ("any", Value::Null),
        ("cover", Value::Null),
        ("gallery", json!([])),
        ("cta", Value::Null),
        ("link", Value::Null),
    ] {
        assert_eq!(empty[handle], value, "{handle}");
    }
    for (handle, input) in [
        ("owner", json!(5)),
        ("owner", json!([L_PERSON])),
        ("owner", json!("")),
        ("friends", json!(L_PERSON)),
        ("friends", json!({})),
        ("cover", json!(true)),
        ("cover", json!("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa")),
        ("gallery", json!([A_IMAGE, null])),
        ("cta", json!(["https://example.com"])),
        ("link", json!({ "url": "https://example.com" })),
    ] {
        assert_eq!(
            refused(apply(&description, json!({ handle: input }))),
            [save(handle, "validation.type")],
            "{handle}: {input}"
        );
    }
}

#[laravel::test]
async fn a_multiple_relation_keeps_editor_order_and_compares_duplicates_in_lowercase() {
    let description = describe(kitchen::configure).await;

    let ordered = applied(apply(
        &description,
        json!({ "friends": [L_UNKNOWN, L_PERSON], "gallery": [A_IMAGE3, A_IMAGE] }),
    ))
    .document;
    let cased = refused(apply(
        &description,
        json!({ "friends": [LETTERED, LETTERED.to_lowercase()] }),
    ));

    assert_eq!(ordered["friends"], json!([L_UNKNOWN, L_PERSON]));
    assert_eq!(ordered["gallery"], json!([A_IMAGE3, A_IMAGE]));
    assert_eq!(cased, [save("friends", "validation.duplicate")]);
}

#[laravel::test]
async fn the_rules_of_a_reference_value_come_once_each_in_the_order_of_its_subsection() {
    let description = describe(kitchen::configure).await;

    // Not a UUID, the same leaf twice, three leaves for two, a known `kitchen` for `person`.
    let friends = refused(apply(
        &description,
        json!({ "friends": [L_KITCHEN, "x", L_KITCHEN, L_PERSON] }),
    ));
    let gallery = refused(apply(
        &description,
        json!({ "gallery": [A_DOC, A_IMAGE, A_DOC, A_IMAGE2, "a\u{7}"] }),
    ));
    let owner = refused(apply(&description, json!({ "owner": "a\u{7}" })));

    assert_eq!(
        friends,
        [
            save("friends", "validation.type"),
            save("friends", "validation.duplicate"),
            problem(
                "friends",
                "validation.maxChoices",
                json!({ "max": 2 }),
                "save"
            ),
            save("friends", "validation.targetType"),
        ]
    );
    assert_eq!(
        gallery,
        [
            save("gallery", "validation.type"),
            save("gallery", "validation.duplicate"),
            problem("gallery", "blocks.max", json!({ "max": 3 }), "save"),
            save("gallery", "validation.assetType"),
            save("gallery", "validation.controlCharacter"),
        ]
    );
    assert_eq!(
        owner,
        [
            save("owner", "validation.type"),
            save("owner", "validation.controlCharacter")
        ]
    );
}

#[laravel::test]
async fn an_asset_field_without_accept_takes_every_kind() {
    let description = changed_kitchen("cover", |cover| {
        cover["options"]["accept"] = json!([]);
    })
    .await;

    let applied = applied(description.apply(
        "kitchen",
        None,
        &doc(json!({ "cover": A_DOC })),
        &TestLookup,
    ));

    assert_eq!(applied.document["cover"], json!(A_DOC));
}

#[laravel::test]
async fn the_minimum_of_a_multiple_relation_or_asset_field_is_publish_tier_and_required_wins() {
    let description = changed_kitchen("friends", |friends| {
        friends["options"]["min"] = json!(2);
    })
    .await;
    let required = changed_kitchen("gallery", |gallery| {
        gallery["required"] = json!(true);
    })
    .await;

    let one_friend = as_json(
        &description
            .publish_problems("kitchen", &doc(json!({ "friends": [L_PERSON] })))
            .expect("kitchen is known"),
    );
    let two_friends = as_json(
        &description
            .publish_problems("kitchen", &doc(json!({ "friends": [L_PERSON, L_UNKNOWN] })))
            .expect("kitchen is known"),
    );
    let no_images = as_json(
        &required
            .publish_problems("kitchen", &doc(json!({ "gallery": [] })))
            .expect("kitchen is known"),
    );
    let one_image = as_json(
        &required
            .publish_problems("kitchen", &doc(json!({ "gallery": [A_IMAGE] })))
            .expect("kitchen is known"),
    );

    let at = |problems: &[Value], path: &str| -> Vec<Value> {
        problems
            .iter()
            .filter(|problem| problem["path"] == path)
            .cloned()
            .collect()
    };
    assert_eq!(
        at(&one_friend, "friends"),
        [problem(
            "friends",
            "validation.minChoices",
            json!({ "min": 2 }),
            "publish"
        )]
    );
    assert_eq!(at(&two_friends, "friends"), Vec::<Value>::new());
    assert_eq!(
        at(&no_images, "gallery"),
        [problem(
            "gallery",
            "validation.required",
            json!({}),
            "publish"
        )]
    );
    assert_eq!(
        at(&one_image, "gallery"),
        [problem(
            "gallery",
            "validation.minItems",
            json!({ "min": 2 }),
            "publish"
        )]
    );
}

#[laravel::test]
async fn problems_checks_the_references_of_a_stored_document() {
    let description = describe(kitchen::configure).await;
    // Stored outside `apply`: readable, but every reference field breaks a rule.
    let stored = doc(json!({
        "owner": L_KITCHEN,
        "friends": [L_PERSON, L_PERSON, L_UNKNOWN],
        "any": L_PERSON,
        "cover": A_DOC,
        "gallery": [A_IMAGE],
        "cta": { "type": "email", "email": "hi@example.com" },
        "link": { "type": "url", "url": "ftp://example.com", "new_tab": true }
    }));

    let problems = as_json(
        &description
            .problems("kitchen", &stored, &TestLookup)
            .expect("kitchen is known"),
    );

    let references: Vec<Value> = problems
        .iter()
        .filter(|problem| {
            ["owner", "friends", "any", "cover", "gallery", "cta", "link"]
                .contains(&problem["path"].as_str().expect("a path"))
        })
        .cloned()
        .collect();
    assert_eq!(
        references,
        [
            save("owner", "validation.targetType"),
            save("friends", "validation.duplicate"),
            problem(
                "friends",
                "validation.maxChoices",
                json!({ "max": 2 }),
                "save"
            ),
            save("cover", "validation.assetType"),
            problem(
                "gallery",
                "validation.minItems",
                json!({ "min": 2 }),
                "publish"
            ),
            save("cta", "validation.linkType"),
            save("link", "validation.url"),
        ]
    );
    // `publish_problems` never asks a lookup.
    assert_eq!(
        as_json(
            &description
                .publish_problems("kitchen", &stored)
                .expect("kitchen is known"),
        )
        .iter()
        .filter(|problem| problem["path"] == "owner")
        .count(),
        0
    );
}

#[laravel::test]
async fn applying_the_read_form_of_references_changes_nothing() {
    let description = describe(kitchen::configure).await;
    let first = applied(apply(
        &description,
        json!({
            "owner": LETTERED,
            "friends": [L_UNKNOWN, L_PERSON.to_uppercase()],
            "any": L_PERSON,
            "cover": A_IMAGE.to_uppercase(),
            "gallery": [A_IMAGE2, A_IMAGE],
            "cta": { "type": "url", "url": "\thttps://Example.com/A \n", "text": "", "extra": 1 },
            "link": { "type": "page", "leaf": LETTERED, "text": "Hi" }
        }),
    ))
    .document;
    let read = description
        .read("kitchen", &first)
        .expect("kitchen is known");

    let second = applied(description.apply("kitchen", Some(&first), &read, &TestLookup));

    assert_eq!(second.document, first);
    assert_eq!(second.changed, Vec::<String>::new());
    assert_eq!(
        first["cta"],
        json!({ "type": "url", "url": "https://Example.com/A", "new_tab": false, "text": null })
    );
    assert_eq!(
        first["link"],
        json!({ "type": "page", "leaf": LETTERED.to_lowercase(), "text": "Hi" })
    );
}

#[laravel::test]
async fn the_rules_of_a_link_come_once_each_in_the_order_of_its_table() {
    let description = describe(kitchen::configure).await;
    let link = |handle: &str, link: Value| refused(apply(&description, json!({ handle: link })));

    assert_eq!(
        link(
            "link",
            json!({ "type": "url", "url": "ftp://example.com/\u{7}", "text": format!("{}\u{7}", "a".repeat(200)) })
        ),
        [
            save("link", "validation.url"),
            problem(
                "link",
                "validation.maxLength",
                json!({ "max": 200 }),
                "save"
            ),
            save("link", "validation.controlCharacter"),
        ]
    );
    assert_eq!(
        link(
            "cta",
            json!({ "type": "email", "email": "not-an-email", "text": "a".repeat(201) })
        ),
        [
            save("cta", "validation.linkType"),
            save("cta", "validation.email"),
            problem("cta", "validation.maxLength", json!({ "max": 200 }), "save"),
        ]
    );
    assert_eq!(
        link(
            "link",
            json!({ "type": "page", "leaf": L_PERSON, "text": "a".repeat(201) })
        ),
        [
            problem(
                "link",
                "validation.maxLength",
                json!({ "max": 200 }),
                "save"
            ),
            save("link", "validation.targetType"),
        ]
    );
    // An incomplete link of a type outside `link_types` still names its type.
    assert_eq!(
        link("cta", json!({ "type": "phone", "phone": " " })),
        [save("cta", "validation.linkType")]
    );
    // A member of the wrong JSON type is only `validation.type`, also with a disallowed type.
    assert_eq!(
        link(
            "cta",
            json!({ "type": "email", "email": "not-an-email", "text": 1 })
        ),
        [save("cta", "validation.type")]
    );
    assert_eq!(
        link(
            "link",
            json!({ "type": "url", "url": "https://example.com", "new_tab": null })
        ),
        [save("link", "validation.type")]
    );
    assert_eq!(
        link("link", json!({ "type": "page", "leaf": "person-1" })),
        [save("link", "validation.type")]
    );
}

#[laravel::test]
async fn a_link_keeps_what_its_rules_allow() {
    let description = describe(kitchen::configure).await;
    let stored = |link: Value| applied(apply(&description, json!({ "link": link }))).document;

    // 200 characters of text, a leaf the lookup does not know, a known routable leaf.
    let text = "é".repeat(200);
    assert_eq!(
        stored(json!({ "type": "page", "leaf": L_UNKNOWN, "text": text }))["link"],
        json!({ "type": "page", "leaf": L_UNKNOWN, "text": text })
    );
    // An incomplete link drops its members unchecked, a long text included.
    assert_eq!(
        stored(json!({ "type": "url", "url": " \t", "text": "a".repeat(201) }))["link"],
        Value::Null
    );
    assert_eq!(
        stored(json!({ "type": "email", "email": " hi@example.com\n", "new_tab": true }))["link"],
        json!({ "type": "email", "email": "hi@example.com", "text": null })
    );
    assert_eq!(
        stored(
            json!({ "type": "url", "url": "HTTP://example.com", "new_tab": false, "text": "Docs" })
        )["link"],
        json!({ "type": "url", "url": "HTTP://example.com", "new_tab": false, "text": "Docs" })
    );
    // A `page` link to a leaf of a content type the description does not know is not known as
    // non-routable.
    let gone = applied(description.apply(
        "kitchen",
        None,
        &doc(json!({ "link": { "type": "page", "leaf": L_UNKNOWN } })),
        &GoneLookup,
    ));
    assert_eq!(
        gone.document["link"],
        json!({ "type": "page", "leaf": L_UNKNOWN, "text": null })
    );
}

/// A lookup that knows every leaf as a `gone` leaf and no asset.
struct GoneLookup;

impl RefLookup for GoneLookup {
    fn leaf(&self, _id: LeafId) -> Option<LeafFacts> {
        Some(LeafFacts {
            content_type: "gone".to_owned(),
        })
    }

    fn asset(&self, _id: AssetId) -> Option<AssetFacts> {
        None
    }
}

#[laravel::test]
async fn a_collection_reports_its_own_problems_in_the_order_of_its_table_before_its_items() {
    let description = describe(kitchen::configure).await;

    let problems = refused(apply(
        &description,
        json!({ "blocks": [
            5,
            { "_uid": "x", "_type": "note", "text": "a" },
            { "_uid": U1, "_type": "row" },
            { "_uid": U2, "_type": "note", "text": "12345678901", "color": 1 },
            { "_uid": U2, "_type": "note", "text": "b" }
        ] }),
    ));

    assert_eq!(
        problems,
        [
            save("blocks", "validation.type"),
            save("blocks", "validation.uid"),
            problem("blocks", "blocks.max", json!({ "max": 3 }), "save"),
            problem(
                &format!("blocks.{U1}"),
                "blocks.notAllowed",
                json!({ "block": "row" }),
                "save"
            ),
            save(&format!("blocks.{U2}.color"), "validation.unknownField"),
            problem(
                &format!("blocks.{U2}.text"),
                "validation.maxLength",
                json!({ "max": 10 }),
                "save"
            ),
            save(&format!("blocks.{U2}"), "validation.uid"),
        ]
    );
    // A value that is not an array is only `validation.type`; `null` is the empty value.
    assert_eq!(
        refused(apply(
            &description,
            json!({ "blocks": { "_uid": U1 }, "rows": "x" })
        )),
        [
            save("blocks", "validation.type"),
            save("rows", "validation.type")
        ]
    );
    let empty = applied(apply(&description, json!({ "blocks": null, "rows": null })));
    assert_eq!(empty.document["blocks"], json!([]));
    assert_eq!(empty.document["rows"], json!([]));
}

#[laravel::test]
async fn a_uid_is_any_uuid_string_stored_in_lowercase_and_compared_as_a_uuid() {
    let description = describe(kitchen::configure).await;
    // Version 1 and the nil UUID are UUID strings too.
    let v1 = "6BA7B810-9DAD-11D1-80B4-00C04FD430C8";
    let nil = "00000000-0000-0000-0000-000000000000";

    let stored = applied(apply(
        &description,
        json!({
            "blocks": [ { "_uid": v1, "_type": "note", "text": "a" } ],
            "rows": [ { "_uid": nil, "name": "r" } ]
        }),
    ));
    assert_eq!(
        stored.document["blocks"][0]["_uid"],
        json!(v1.to_lowercase())
    );
    assert_eq!(stored.document["rows"][0]["_uid"], json!(nil));

    // The same identifier in two letter cases is used twice.
    assert_eq!(
        refused(apply(
            &description,
            json!({
                "blocks": [ { "_uid": U1.to_uppercase(), "_type": "note", "text": "a" } ],
                "rows": [ { "_uid": U1, "name": "r" } ]
            }),
        )),
        [save(&format!("rows.{U1}"), "validation.uid")]
    );
    // A `_uid` that is present must be a UUID string: `null`, a number, a UUID without hyphens.
    for uid in [
        json!(null),
        json!(7),
        json!("c0000000000040008000000000000001"),
        json!(format!("{{{U1}}}")),
    ] {
        assert_eq!(
            refused(apply(
                &description,
                json!({ "rows": [ { "_uid": uid.clone(), "name": "r" } ] })
            )),
            [save("rows", "validation.uid")],
            "{uid}"
        );
    }
}

#[laravel::test]
async fn a_list_item_has_no_type_and_its_unknown_keys_are_refused() {
    let description = describe(kitchen::configure).await;

    assert_eq!(
        refused(apply(
            &description,
            json!({ "rows": [ { "_uid": U1, "_type": "row", "name": "r", "color": 1 } ] }),
        )),
        [
            save(&format!("rows.{U1}._type"), "validation.unknownField"),
            save(&format!("rows.{U1}.color"), "validation.unknownField"),
        ]
    );
    // An item that leaves out a field gets its default; the stored item's fields are not kept.
    let stored =
        doc(json!({ "rows": [ { "_uid": U1, "name": "r", "amount": 2.5, "doc": A_DOC } ] }));
    let replaced = applied(apply_to(
        &description,
        &stored,
        json!({ "rows": [ { "_uid": U1, "name": "s" } ] }),
    ));
    assert_eq!(
        replaced.document["rows"],
        json!([ { "_uid": U1, "name": "s", "amount": null, "doc": null } ])
    );
    assert_eq!(replaced.changed, ["rows"]);
}

#[laravel::test]
async fn a_uid_used_twice_counts_the_fields_the_input_does_not_set() {
    let description = describe(kitchen::configure).await;
    // `rows` keeps its stored item `U1`, later in the document than `blocks`.
    let stored = doc(json!({
        "rows": [ { "_uid": U1, "name": "r" } ],
        "blocks": [
            { "_uid": U2, "_type": "note", "text": "a" },
            { "_uid": U2, "_type": "note", "text": "b" }
        ]
    }));

    assert_eq!(
        refused(apply_to(
            &description,
            &stored,
            json!({ "blocks": [ { "_uid": U1, "_type": "note", "text": "a" } ] }),
        )),
        [save(&format!("rows.{U1}"), "validation.uid")]
    );
    // Two stored items with the same identifier in fields the input does not set are no problem
    // of this write.
    let untouched = applied(apply_to(&description, &stored, json!({ "title": "T" })));
    assert_eq!(untouched.document["blocks"], stored["blocks"]);
    // `problems` checks every field as input, so it finds them.
    let problems = as_json(
        &description
            .problems("kitchen", &stored, &TestLookup)
            .expect("kitchen is known"),
    );
    assert!(
        problems.contains(&save(&format!("blocks.{U2}"), "validation.uid")),
        "{problems:?}"
    );
}

#[laravel::test]
async fn unknown_keys_are_carried_over_by_uid_within_the_same_top_level_field_only() {
    let description = describe(kitchen::configure).await;
    let stored = doc(json!({
        "blocks": [ { "_uid": U1, "_type": "box", "old": "box", "items": [
            { "_uid": U2, "_type": "note", "text": "a", "old": "note", "see": null }
        ] } ],
        "rows": [ { "_uid": U3, "name": "r", "old": "row" } ]
    }));

    // The nested note moves to the top of `blocks`; the row's identifier moves to `blocks` while
    // `rows` is emptied.
    let applied = applied(apply_to(
        &description,
        &stored,
        json!({
            "blocks": [
                { "_uid": U2, "_type": "note", "text": "b" },
                { "_uid": U3, "_type": "note", "text": "c" }
            ],
            "rows": []
        }),
    ));

    assert_eq!(
        applied.document["blocks"],
        json!([
            { "_uid": U2, "_type": "note", "text": "b", "see": null, "old": "note" },
            { "_uid": U3, "_type": "note", "text": "c", "see": null }
        ])
    );
    assert_eq!(applied.document["rows"], json!([]));
    // The carried keys never count as a change, and the read form leaves them out.
    let again = applied_read(&description, &applied.document);
    assert_eq!(again.changed, Vec::<String>::new());
    assert_eq!(again.document, applied.document);
}

/// `apply` of the read form of `document` onto it.
fn applied_read(description: &SchemaDescription, document: &Fields) -> Applied {
    let read = description
        .read("kitchen", document)
        .expect("kitchen is known");
    applied(description.apply("kitchen", Some(document), &read, &TestLookup))
}

#[laravel::test]
async fn problems_checks_blocks_and_rows_of_a_stored_document_in_document_order() {
    let description = describe(kitchen::configure).await;
    let stored = doc(json!({
        "blocks": [
            { "_uid": U1, "_type": "note", "text": "12345678901", "see": L_PERSON },
            { "_uid": U2, "_type": "box", "items": [] },
            { "_uid": U3, "_type": "box", "items": [ { "_uid": U4, "_type": "note", "text": "" } ] },
            { "_uid": U5, "_type": "note", "text": "a" }
        ],
        "rows": [ { "_uid": U1, "name": "" } ]
    }));

    let problems = as_json(
        &description
            .problems("kitchen", &stored, &TestLookup)
            .expect("kitchen is known"),
    );
    let collections: Vec<Value> = problems
        .iter()
        .filter(|problem| {
            let path = problem["path"].as_str().expect("a path");
            path.starts_with("blocks") || path.starts_with("rows")
        })
        .cloned()
        .collect();

    assert_eq!(
        collections,
        [
            problem("blocks", "blocks.max", json!({ "max": 3 }), "save"),
            problem(
                &format!("blocks.{U1}.text"),
                "validation.maxLength",
                json!({ "max": 10 }),
                "save"
            ),
            save(&format!("blocks.{U1}.see"), "validation.targetType"),
            problem(
                &format!("blocks.{U2}.items"),
                "blocks.min",
                json!({ "min": 1, "block": "note" }),
                "publish"
            ),
            problem(
                &format!("blocks.{U3}.items.{U4}.text"),
                "validation.required",
                json!({}),
                "publish"
            ),
            save(&format!("rows.{U1}"), "validation.uid"),
            problem(
                &format!("rows.{U1}.name"),
                "validation.required",
                json!({}),
                "publish"
            ),
        ]
    );
}

#[laravel::test]
async fn a_required_blocks_field_that_is_empty_reports_only_required() {
    let description = changed_kitchen("blocks", |field| field["required"] = json!(true)).await;

    let empty = as_json(
        &description
            .publish_problems("kitchen", &doc(json!({ "blocks": [] })))
            .expect("kitchen is known"),
    );

    assert!(empty.contains(&problem(
        "blocks",
        "validation.required",
        json!({}),
        "publish"
    )));
    assert!(empty.iter().all(|problem| problem["key"] != "blocks.min"));
}

#[laravel::test]
async fn schema_path_replaces_block_uids_by_their_type_and_removes_item_uids() {
    let description = describe(kitchen::configure).await;
    let document = references_document(&description);
    let schema_path = |path: &str| {
        description
            .schema_path("kitchen", &document, &FieldPath::from(path))
            .expect("kitchen is known")
    };

    for (path, expected) in [
        (String::new(), Some("")),
        ("title".to_owned(), Some("title")),
        ("meta.keywords".to_owned(), Some("meta.keywords")),
        ("blocks".to_owned(), Some("blocks")),
        (format!("blocks.{U1}"), Some("blocks.box")),
        (
            format!("blocks.{U1}.items.{U2}.see"),
            Some("blocks.box.items.note.see"),
        ),
        (format!("rows.{U3}"), Some("rows")),
        (format!("rows.{U3}.doc"), Some("rows.doc")),
        // Not in the read form.
        (format!("blocks.{U2}"), None),
        (format!("blocks.{U1}.items.{U2}.nope"), None),
        (format!("blocks.{U1}.see"), None),
        (format!("blocks.{}", U1.to_uppercase()), None),
        ("title.x".to_owned(), None),
        ("friends.0".to_owned(), None),
        ("meta.color".to_owned(), None),
        ("legacy".to_owned(), None),
        ("@slug".to_owned(), None),
    ] {
        assert_eq!(schema_path(&path).as_deref(), expected, "{path:?}");
    }
    // A block of a type outside the field's set is left out of the read form and has no schema path.
    let gone = doc(json!({ "blocks": [ { "_uid": U1, "_type": "gone", "x": 1 } ] }));
    assert_eq!(
        description.schema_path(
            "kitchen",
            &gone,
            &FieldPath::from(format!("blocks.{U1}").as_str())
        ),
        Ok(None)
    );
    assert_eq!(
        description.schema_path("nope", &document, &FieldPath::root()),
        Err(SchemaError::UnknownContentType("nope".to_owned()))
    );
}

#[laravel::test]
async fn references_are_read_from_the_read_form_once_per_field_and_target() {
    let description = describe(kitchen::configure).await;
    // Stored outside `apply`: a duplicate, upper case, a block left out of the read form, a link
    // that is not a page link, an unreadable relation.
    let stored = doc(json!({
        "friends": [L_PERSON, L_PERSON.to_uppercase(), "x"],
        "owner": 5,
        "any": L_UNKNOWN.to_uppercase(),
        "link": { "type": "url", "url": "https://example.com" },
        "cta": { "type": "page", "leaf": L_KITCHEN },
        "blocks": [
            { "_uid": U1, "_type": "gone", "see": L_KITCHEN },
            { "_uid": U2, "_type": "note", "text": "a", "see": L_KITCHEN },
            { "_uid": U3, "_type": "note", "text": "b", "see": L_KITCHEN }
        ]
    }));

    let references = description
        .references("kitchen", &stored)
        .expect("kitchen is known");

    let top = |field: &str, target: RefTarget, via: RefVia| reference(field, field, target, via);
    assert_eq!(
        references,
        [
            top("friends", leaf(L_PERSON), RefVia::Relation),
            top("any", leaf(L_UNKNOWN), RefVia::Relation),
            top("cta", leaf(L_KITCHEN), RefVia::Link),
            reference(
                &format!("blocks.{U2}.see"),
                "blocks.note.see",
                leaf(L_KITCHEN),
                RefVia::Relation
            ),
            reference(
                &format!("blocks.{U3}.see"),
                "blocks.note.see",
                leaf(L_KITCHEN),
                RefVia::Relation
            ),
        ]
    );
    assert_eq!(
        description.references("kitchen", &Fields::new()),
        Ok(Vec::new())
    );
    assert_eq!(
        description.references("nope", &Fields::new()),
        Err(SchemaError::UnknownContentType("nope".to_owned()))
    );
}

#[test]
fn ref_via_has_its_wire_forms() {
    for (via, wire) in [
        (RefVia::Relation, "relation"),
        (RefVia::Asset, "asset"),
        (RefVia::Link, "link"),
        (RefVia::RichTextLink, "rich-text-link"),
        (RefVia::RichTextImage, "rich-text-image"),
    ] {
        assert_eq!(via.wire(), wire);
        assert_eq!(
            serde_json::to_value(via).expect("serializable"),
            json!(wire)
        );
        assert_eq!(
            serde_json::from_value::<RefVia>(json!(wire)).expect("deserializable"),
            via
        );
    }
}

/// The working draft of a leaf of the UX fixture on `demo-en`, as `eddie` reads it.
async fn eddies_draft(app: &TestApp, name: &str) -> Value {
    app.as_user("eddie")
        .read_json(
            "leaf_get",
            json!({ "leaf": oxleaf::testing::fixture_id(name).to_string(), "site": "demo-en" }),
        )
        .await
        .unwrap_or_else(|error| panic!("eddie reads {name}: {error}"))
}

/// `eddie` saves `fields` on a leaf of the UX fixture on `demo-en` at the version he reads.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn eddie_saves(app: &TestApp, name: &str, fields: Value) -> Result<Value, oxleaf::Error> {
    let version = eddies_draft(app, name).await["version"].clone();
    app.as_user("eddie")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": oxleaf::testing::fixture_id(name).to_string(), "site": "demo-en",
                "base_version": version, "fields": fields,
            }),
        )
        .await
}

#[laravel::test]
async fn ac_ftype_20_a_text_over_its_maximum_is_refused_by_the_dispatcher() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = eddies_draft(&app, "leaf.helloOxleaf").await;

    let error = eddie_saves(
        &app,
        "leaf.helloOxleaf",
        json!({ "summary": "a".repeat(301) }),
    )
    .await
    .expect_err("301 letters, 300 at most");

    assert_eq!(error.kind, oxleaf::ErrorKind::ValidationFailed, "{error}");
    assert_eq!(
        error.to_json()["error"]["problems"],
        json!([problem(
            "summary",
            "validation.maxLength",
            json!({ "max": 300 }),
            "save"
        )])
    );
    let after = eddies_draft(&app, "leaf.helloOxleaf").await;
    assert_eq!(after["fields"]["summary"], before["fields"]["summary"]);
    assert_eq!(after["version"], before["version"]);
}

#[laravel::test]
async fn ac_ftype_21_an_empty_required_field_blocks_publishing_only() {
    let app = TestApp::fixture(Fixture::Ux).await;

    eddie_saves(
        &app,
        "leaf.releaseNotes",
        json!({ "title": "Release notes 0.1.1" }),
    )
    .await
    .expect("an empty category does not block saving");

    let stored = ux_draft(&app, "leaf.releaseNotes", "demo-en").await;
    assert_eq!(stored["title"], "Release notes 0.1.1");
    let found = app
        .resolve::<SchemaDescription>()
        .publish_problems("article", &stored)
        .expect("a known content type");
    assert_eq!(
        as_json(&found),
        [problem(
            "category",
            "validation.required",
            json!({}),
            "publish"
        )]
    );
}

#[laravel::test]
async fn ac_ftype_22_an_invalid_email_over_mcp_gets_the_problems_the_admin_gets() {
    use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;

    let app = TestApp::fixture(Fixture::Ux).await;
    let fields = json!({ "author_email": "not-an-email" });
    let v =
        crate::mcp::agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;

    let response = crate::mcp::call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_update",
        crate::mcp::update_arguments(&app, "leaf.helloOxleaf", "demo-en", v, fields.clone()),
    )
    .await;
    let eddies = crate::cli::current_version(&app, "eddie", "leaf.helloOxleaf", "demo-en").await;
    let by_eddie = app
        .as_user("eddie")
        .dispatch_json(
            "leaf_update",
            crate::mcp::update_arguments(&app, "leaf.helloOxleaf", "demo-en", eddies, fields),
        )
        .await
        .expect_err("the email is invalid");

    let error = crate::mcp::tool_error(&response);
    assert_eq!(error["kind"], "validation_failed", "{error:#}");
    let expected = json!([
        { "path": "author_email", "key": "validation.email", "args": {}, "tier": "save" }
    ]);
    assert_eq!(error["problems"], expected);
    assert_eq!(by_eddie.to_json()["error"]["problems"], expected);
}

/// `apply("episode", None, input, the test lookup)` in the schema `Media`.
fn apply_episode(description: &SchemaDescription, input: Value) -> Result<Applied, ApplyError> {
    description.apply("episode", None, &doc(input), &TestLookup)
}

#[laravel::test]
async fn ac_ftype_67_an_embed_takes_its_video_from_the_url() {
    let description = describe(media::configure).await;

    let youtube = applied(apply_episode(
        &description,
        json!({ "video": {
            "url": " https://youtu.be/dQw4w9WgXcQ?t=90 ", "title": " Launch ", "caption": "",
            "poster": A_IMAGE, "provider": "vimeo", "html": "<iframe>",
        } }),
    ));
    let vimeo = applied(apply_episode(
        &description,
        json!({ "video": {
            "url": "https://vimeo.com/76979871/8272103f6e", "title": "Teaser", "start": 5,
            "aspect_ratio": "4/3", "duration": 61, "status": "ok",
            "fetched_at": "2026-12-19T10:00:00Z",
            "poster": { "asset": A_IMAGE, "source": "provider" },
        } }),
    ));

    assert_eq!(
        youtube.document["video"],
        json!({
            "provider": "youtube", "id": "dQw4w9WgXcQ",
            "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ", "start": 90, "hash": null,
            "title": "Launch", "caption": null, "aspect_ratio": "16/9", "duration": null,
            "poster": { "asset": A_IMAGE, "source": "custom" }, "status": "pending",
            "fetched_at": null,
        })
    );
    assert_eq!(
        vimeo.document["video"],
        json!({
            "provider": "vimeo", "id": "76979871",
            "url": "https://vimeo.com/76979871/8272103f6e", "start": 5, "hash": "8272103f6e",
            "title": "Teaser", "caption": null, "aspect_ratio": "4/3", "duration": 61,
            "poster": { "asset": A_IMAGE, "source": "provider" }, "status": "ok",
            "fetched_at": "2026-12-19T10:00:00Z",
        })
    );
    assert_eq!(
        description
            .references("episode", &vimeo.document)
            .expect("references")
            .iter()
            .map(|reference| (reference.schema_path.as_str(), reference.via.wire()))
            .collect::<Vec<_>>(),
        [("video", "asset")]
    );
}

#[laravel::test]
async fn ac_ftype_68_an_embed_refuses_what_names_no_video() {
    let description = describe(media::configure).await;
    let long = "a".repeat(201);

    let cases = [
        (
            json!({ "url": "https://example.com/video" }),
            json!([save("video", "validation.embedProvider")]),
        ),
        (
            json!("https://youtu.be/dQw4w9WgXcQ"),
            json!([save("video", "validation.type")]),
        ),
        (
            json!({ "url": 5 }),
            json!([save("video", "validation.type")]),
        ),
        (
            json!({ "url": "https://youtu.be/dQw4w9WgXcQ", "status": "done" }),
            json!([save("video", "validation.type")]),
        ),
        (
            json!({ "url": "https://youtu.be/dQw4w9WgXcQ", "title": long }),
            json!([problem(
                "video",
                "validation.maxLength",
                json!({ "max": 200 }),
                "save"
            )]),
        ),
        (
            json!({ "url": "https://youtu.be/dQw4w9WgXcQ", "title": "Doc", "poster": A_DOC }),
            json!([save("video", "validation.assetType")]),
        ),
    ];
    for (video, expected) in cases {
        let problems = refused(apply_episode(&description, json!({ "video": video })));
        assert_eq!(Value::Array(problems), expected, "{video}");
    }
}

#[laravel::test]
async fn ac_ftype_69_an_embed_needs_a_title_to_publish_and_reads_leniently() {
    let description = describe(media::configure).await;
    let untitled = applied(apply_episode(
        &description,
        json!({ "video": { "url": "https://youtu.be/dQw4w9WgXcQ" } }),
    ));

    let problems = description
        .problems("episode", &untitled.document, &TestLookup)
        .expect("problems");
    let empty = description
        .problems("episode", &doc(json!({ "video": null })), &TestLookup)
        .expect("problems");
    let read = description.read(
        "episode",
        &doc(json!({
            "video": { "provider": "dailymotion", "id": "x", "url": "https://x.test" },
            "extra": { "provider": "youtube", "id": "dQw4w9WgXcQ", "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ", "aspect_ratio": "wide" },
        })),
    );

    assert_eq!(
        as_json(&problems),
        [problem(
            "video",
            "validation.embedTitle",
            json!({}),
            "publish"
        )]
    );
    assert_eq!(
        as_json(&empty),
        [problem(
            "video",
            "validation.required",
            json!({}),
            "publish"
        )]
    );
    let read = read.expect("read");
    assert_eq!(read["video"], Value::Null);
    assert_eq!(read["extra"]["aspect_ratio"], "16/9");
    assert_eq!(read["extra"]["status"], "pending");
    assert_eq!(read["extra"]["title"], "");
}

/// `AssetLab` with the content type `episode` of `Media`.
fn lab_with_episodes(ox: &mut oxleaf::prelude::Oxleaf) {
    asset_lab::configure(ox);
    ox.content_type::<media::Episode>();
}

/// An `AssetLab` app with episodes in which `uma` uploaded `quad.png` and `report.docx`, and the
/// identifiers of that image and that document.
async fn episode_lab() -> (TestApp, String, String) {
    let app = asset_lab::with(lab_with_episodes).build().await;
    let uma = app.as_user("uma");
    let mut ids = Vec::new();
    for file in ["quad.png", "report.docx"] {
        let uploaded = crate::assets_support::uploads(&app, &uma, file, "")
            .await
            .unwrap_or_else(|error| panic!("uma uploads {file}: {error}"));
        ids.push(uploaded.id().to_owned());
    }
    let document = ids.pop().expect("report.docx");
    let image = ids.pop().expect("quad.png");
    (app, image, document)
}

/// `leaf_create` of an episode on `lab-en` by `uma` with this `video`: its output, or the JSON
/// of its error.
async fn create_episode(app: &TestApp, video: Value) -> Result<Value, Value> {
    app.as_user("uma")
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "lab-en", "content_type": "episode",
                "fields": { "title": "Launch", "video": video },
            }),
        )
        .await
        .map_err(|error| error.to_json())
}

#[laravel::test]
async fn saving_looks_up_the_poster_of_an_embed_input_that_gives_only_its_url() {
    let (app, image, document) = episode_lab().await;
    let url = "https://youtu.be/dQw4w9WgXcQ";

    let by_identifier = create_episode(
        &app,
        json!({ "url": url, "title": "Launch", "poster": document }),
    )
    .await
    .expect_err("a document as poster");
    let by_object = create_episode(
        &app,
        json!({ "url": url, "title": "Launch", "poster": { "asset": document } }),
    )
    .await
    .expect_err("a document as poster");
    create_episode(
        &app,
        json!({ "url": url, "title": "Launch", "poster": image }),
    )
    .await
    .expect("an image as poster");

    for json in [by_identifier, by_object] {
        assert_eq!(json["error"]["kind"], "validation_failed", "{json:#}");
        assert_eq!(
            json["error"]["problems"],
            json!([save("video", "validation.assetType")]),
            "{json:#}"
        );
    }
}

#[laravel::test]
async fn an_embed_poster_is_found_by_its_field_and_anywhere() {
    let (app, image, _) = episode_lab().await;
    let created = create_episode(
        &app,
        json!({ "url": "https://youtu.be/dQw4w9WgXcQ", "title": "Launch", "poster": image }),
    )
    .await
    .expect("an image as poster");
    let asset = AssetId::from_str(&image).expect("an asset id");
    let storage = app.storage();
    let drafts = || {
        oxleaf::Leaf::<media::Episode>::query()
            .site("lab-en")
            .working_draft()
    };
    let ids = |leaves: Vec<oxleaf::Leaf<media::Episode>>| -> Vec<String> {
        leaves.iter().map(|leaf| leaf.id.to_string()).collect()
    };

    let anywhere = drafts().references_asset(asset).get(&storage).await;
    let in_field = drafts().where_asset("video", asset).get(&storage).await;
    let elsewhere = drafts().where_asset("extra", asset).get(&storage).await;

    let leaf = created["leaf"].as_str().expect("the new leaf's id");
    assert_eq!(ids(anywhere.expect("references_asset")), [leaf]);
    assert_eq!(ids(in_field.expect("where_asset on the embed")), [leaf]);
    assert_eq!(
        ids(elsewhere.expect("where_asset on the other embed")),
        Vec::<String>::new()
    );
}
