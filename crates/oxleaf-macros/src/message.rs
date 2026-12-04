//! The messages of the compile errors of the derives (docs/spec/content-model.md 2.6).
//!
//! Each normative text of 2.6 is part of a message here. The `.stderr` snapshots of the
//! compile-fail cases `crates/oxleaf/tests/compile-fail/ac_schema_*.rs` (written by slice S-04)
//! contain these messages in full, and no later slice may change those snapshots
//! (docs/spec/slices.md 2.3): later slices leave every text here unchanged. A new rule gets a new
//! message.
//!
//! The constants are the messages of the checks that run at compile time on a field's type: the
//! derive emits them as `panic!` literals, so they hold no `{` or `}`.

/// CE-01.
pub(crate) fn struct_only(derive: &str) -> String {
    format!("`{derive}` can only be derived for a struct with named fields and no generics")
}

/// CE-02.
pub(crate) const BLOCK_SET_ONLY: &str =
    "`BlockSet` can only be derived for an enum whose variants each wrap one block type";

/// CE-03.
pub(crate) const EMPTY_BLOCK_SET: &str = "a block set needs at least one block";

/// CE-06.
pub(crate) fn field_handle(handle: &str) -> String {
    format!(
        "field handles must match ^[a-z][a-z0-9_]*$ and have at most 64 characters: `{handle}` does not"
    )
}

/// CE-07, for `title` and `tab` on a field of a block or a field group.
pub(crate) fn content_type_field_only(option: &str) -> String {
    format!("`{option}` is only allowed on fields of a content type")
}

/// CE-07, for `#[tabs]` on a block or a field group (section 3.6).
pub(crate) const TABS_ON_CONTENT_TYPE_ONLY: &str = "`#[tabs]` is only allowed on a content type, because `tab` is only allowed on fields of a content type";

/// CE-08.
pub(crate) const NOT_SHAREABLE: &str = "a field of this type cannot be `#[shared]`: only text, number, boolean, date-time, email, select, multi-select, relation, asset and link fields can";

/// CE-09.
pub(crate) const NOT_INDEXABLE: &str =
    "a field of this type cannot be `#[indexed]`: link, blocks, struct and list fields cannot";

/// CE-10. `option` is the option's name without its value.
pub(crate) fn not_allowed(option: &str) -> String {
    format!("`{option}` is not allowed on this field type")
}

/// CE-11.
pub(crate) fn unknown_option(key: &str) -> String {
    format!("unknown option `{key}`")
}

/// CE-11, for a rich text feature in both `allow` and `deny` (section 7.2).
pub(crate) fn feature_in_both(feature: &str) -> String {
    format!(
        "unknown option `{feature}` in `deny`: a rich text feature is in `allow` or in `deny`, not in both"
    )
}

/// CE-12.
pub(crate) const NEEDS_DEFAULT: &str = "a number or select field without `Option` always has a value, so it needs `#[field(default = ...)]` or an `Option`";

/// CE-13, for a second `#[field(title)]`.
pub(crate) fn second_title(first: &str) -> String {
    format!(
        "a content type has exactly one title field, and `#[field(title)]` is already on `{first}`"
    )
}

/// CE-13 and CE-14, for a field named `title` that cannot be the title field while no field
/// carries `#[field(title)]`.
pub(crate) const NAMED_TITLE: &str = "a content type has exactly one title field: without `#[field(title)]` it is the field named `title`, and the title field must be a single-line text field";

/// CE-14.
pub(crate) const TITLE_TYPE: &str = "the title field must be a single-line text field";

/// CE-15.
pub(crate) fn unknown_tab(tab: &str, declared: bool) -> String {
    if declared {
        format!("unknown tab `{tab}`: `#[tabs(...)]` does not declare it")
    } else {
        format!("unknown tab `{tab}`: the content type declares no `#[tabs(...)]`")
    }
}

/// CE-16, for `preview` on a routable content type.
pub(crate) const PREVIEW_ON_NON_ROUTABLE_ONLY: &str =
    "`preview` is only allowed on a non-routable content type";

/// CE-16, for `page` on a non-routable content type.
pub(crate) const PAGE_ON_ROUTABLE_ONLY: &str = "`page` is only allowed on a routable content type";

/// CE-17. `parent` and `child` are the Rust paths as written.
pub(crate) fn parent_and_child(parent: &str, child: &str, parent_routable: bool) -> String {
    let (is, must) = if parent_routable {
        ("routable", "routable")
    } else {
        ("non-routable", "non-routable")
    };
    format!(
        "routable and non-routable content types cannot be parent and child: `{parent}` is {is}, so its child `{child}` must be {must} too"
    )
}

/// CE-18.
pub(crate) fn type_handle(handle: &str) -> String {
    format!(
        "handles must be lowercase kebab-case (^[a-z][a-z0-9]*(-[a-z0-9]+)*$, at most 64 characters): `{handle}` is not"
    )
}

/// CE-19.
pub(crate) const OPTIONS_ONLY: &str =
    "`Options` can only be derived for an enum with unit variants and at least one variant";

/// CE-20.
pub(crate) fn duplicate_option_value(value: &str) -> String {
    format!("duplicate option value `{value}`")
}

/// CE-21, for `Rel` without a type parameter and without `to(...)`.
pub(crate) const NEEDS_TO: &str = "a relation declared with `Rel` without a type parameter needs `to(...)`: name its target content types, as in `#[field(to(Page, Article))]`";

/// CE-21, for `to(...)` on `Rel<T>`.
pub(crate) const TO_ON_UNTYPED_REL_ONLY: &str = "`to(...)` is only allowed on `Rel` without a type parameter: `Rel<T>` already names its one target type";

/// CE-22.
pub(crate) const MIN_ABOVE_MAX: &str = "`min` must not be greater than `max`";

/// CE-23.
pub(crate) const LABEL_PAIRS: &str = r#"labels take language = "text" pairs"#;

/// CE-25.
pub(crate) const PREVIEW_PATH: &str = "a preview target is a path that starts with /, has no empty segment, does not end with / unless it is /, and has no whitespace, ? or #";

/// CE-26, for `#[shared]` or `#[indexed]` on a field of a block.
pub(crate) fn keyed_in_block(attribute: &str) -> String {
    format!("`#[{attribute}]` is not allowed inside a block or a list item")
}

/// CE-26, for a field group with a `#[shared]` or `#[indexed]` field used as `List<G>` or as a
/// field of a block.
pub(crate) const KEYED_GROUP: &str = "a field group with a `#[shared]` or `#[indexed]` field is not allowed inside a block or a list item";

// --- Rules without a CE number ------------------------------------------------------------------

/// A flag such as `required` written with a value.
pub(crate) fn takes_no_value(key: &str) -> String {
    format!("`{key}` takes no value")
}

/// `width` other than "full" or "half" (2.5).
pub(crate) const WIDTH: &str = r#"`width` is "full" or "half""#;

/// `headings(...)` without levels or with a level outside 1 to 6 (7.2).
pub(crate) const HEADING_LEVELS: &str = "`headings` takes heading levels from 1 to 6";

/// A decimal `min` or `max` on a field that is not a decimal number (2.5).
pub(crate) fn decimal_bound(option: &str) -> String {
    format!("`{option}` takes a decimal literal only on a decimal number field")
}

/// A negative `min` or `max` on a field that is not a number (2.5).
pub(crate) fn negative_bound(option: &str) -> String {
    format!("`{option}` takes a negative value only on a number field")
}

/// `#[picker(<group>)]` on a variant naming a group the enum does not declare (2.3).
pub(crate) fn unknown_picker_group(group: &str) -> String {
    format!("unknown picker group `{group}`: `#[picker(...)]` on the enum does not declare it")
}

/// A tab or picker group declared twice.
pub(crate) fn duplicate(what: &str, handle: &str) -> String {
    format!("duplicate {what} `{handle}`")
}
