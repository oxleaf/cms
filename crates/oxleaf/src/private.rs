//! What the code that the derives of `oxleaf-macros` generate calls. Not part of the API: names
//! and signatures here change whenever the derives change.
//!
//! No function here bounds a type parameter by `FieldValue`: the generated code reaches a field
//! type's items through `<T as SealedFieldValue>::…` paths and hands plain values and function
//! pointers to these helpers, so a Rust type that is not a field type gives one error at the site's
//! own tokens (see `crate::schema::field_value`).

use serde_json::Value;
pub use serde_json::{Map, Value as JsonValue};
pub use std::any::TypeId;

pub use crate::schema::field_value::{
    FieldAttrs, FieldDescription, FieldInfo, NoDefault, SealedFieldValue,
};
use crate::schema::{
    FieldDef, FieldGroup, FieldKind, FieldType, Fields, Label, OptionDef, Options, PickerGroup,
    SchemaBuilder, TabDef, Width, humanize,
};

/// The texts of a `#[label]`, `#[label_plural]` or `#[help]` attribute: `(language, text)`.
pub type Pairs<'a> = &'a [(&'a str, &'a str)];

fn with_pairs(mut label: Label, pairs: Pairs<'_>) -> Label {
    for (language, text) in pairs {
        label = label.with(language, *text);
    }
    label
}

/// The label of a type, a tab, a picker group or an option: the declared texts, with the
/// humanized handle as the English text when `en` is not declared.
#[must_use]
pub fn label(handle: &str, pairs: Pairs<'_>) -> Label {
    with_pairs(Label::new(humanize(handle)), pairs)
}

/// The plural label of a content type or block: the declared texts, with the English label
/// followed by `s` when no `en` plural is declared.
#[must_use]
pub fn plural(label: &Label, pairs: Pairs<'_>) -> Label {
    with_pairs(Label::new(format!("{}s", label.en())), pairs)
}

/// A field's own `#[label]` (with the humanized handle as the English text when `en` is not
/// declared), or `None` without one.
#[must_use]
pub fn field_label(handle: &str, pairs: Option<Pairs<'_>>) -> Option<Label> {
    pairs.map(|pairs| label(handle, pairs))
}

/// A `#[help]` text, or `None` without one. Without a declared `en`, the first declared text is
/// the English one.
#[must_use]
pub fn help(pairs: Option<Pairs<'_>>) -> Option<Label> {
    let pairs = pairs?;
    let en = pairs
        .iter()
        .find(|(language, _)| *language == "en")
        .or_else(|| pairs.first())
        .map_or("", |(_, text)| *text);
    Some(with_pairs(Label::new(en), pairs))
}

/// A tab of a content type.
#[must_use]
pub fn tab(handle: &str, pairs: Pairs<'_>) -> TabDef {
    TabDef {
        handle: handle.to_owned(),
        label: label(handle, pairs),
    }
}

/// A picker group of a block set: the blocks of the variants at `members`, in variant order.
#[must_use]
pub fn picker_group(
    handle: &str,
    pairs: Pairs<'_>,
    blocks: &[String],
    members: &[usize],
) -> PickerGroup {
    PickerGroup {
        handle: handle.to_owned(),
        label: label(handle, pairs),
        blocks: members
            .iter()
            .filter_map(|index| blocks.get(*index).cloned())
            .collect(),
    }
}

/// An option of an `Options` enum.
#[must_use]
pub fn option_def(value: &str, pairs: Pairs<'_>) -> OptionDef {
    OptionDef {
        value: value.to_owned(),
        label: label(value, pairs),
    }
}

/// What the derive knows of one field.
pub struct FieldSpec<'a> {
    pub handle: &'a str,
    pub label: Option<Label>,
    pub help: Option<Label>,
    pub required: bool,
    pub shared: bool,
    pub indexed: bool,
    /// Whether the field follows on a site that follows another: its own `follows`, else the
    /// default of its content type (`true` in a block or a field group).
    pub follows: bool,
    pub tab: Option<&'a str>,
    pub width: Width,
    /// A declared default in the stored shape.
    pub default: Option<Value>,
    pub attrs: FieldAttrs<'a>,
}

/// How a field type describes itself: `<T as SealedFieldValue>::__describe`.
pub type Describe = fn(&mut SchemaBuilder, &FieldAttrs<'_>) -> FieldDescription;

/// The definition of a declared field whose type describes itself with `describe`.
pub fn field(builder: &mut SchemaBuilder, spec: FieldSpec<'_>, describe: Describe) -> FieldDef {
    let FieldDescription { kind, empty } = describe(builder, &spec.attrs);
    // A field whose type is a field group takes the group's label; every other field without a
    // label of its own takes its humanized handle.
    let label = spec.label.unwrap_or_else(|| match &kind {
        FieldKind::Struct { group } => builder
            .group_label(group)
            .cloned()
            .unwrap_or_else(|| Label::new(humanize(group))),
        _ => Label::new(humanize(spec.handle)),
    });
    FieldDef {
        handle: spec.handle.to_owned(),
        kind,
        label,
        help: spec.help,
        required: spec.required,
        shared: spec.shared,
        indexed: spec.indexed,
        implicit: false,
        follows: spec.follows,
        tab: spec.tab.map(str::to_owned),
        width: spec.width,
        default: spec.default.unwrap_or(empty),
    }
}

/// The implicit title field of a content type without a declared one. It follows unless the
/// content type declares `follows = false`.
#[must_use]
pub fn implicit_title(tab: Option<&str>, follows: bool) -> FieldDef {
    FieldDef {
        handle: "title".to_owned(),
        kind: FieldKind::Text {
            multiline: false,
            monospace: false,
            max: Some(120),
        },
        label: Label::new("Title").with("nl", "Titel"),
        help: None,
        required: true,
        shared: false,
        indexed: false,
        implicit: true,
        follows,
        tab: tab.map(str::to_owned),
        width: Width::Full,
        default: Value::from(""),
    }
}

/// The typed value of a field declared with `attrs`: the stored value when it is readable, else
/// the default, else the type's empty value. Never fails. `read` and `zero` are
/// `<T as SealedFieldValue>::__read_field` and `__zero`.
pub fn read<T>(
    fields: &Fields,
    handle: &str,
    default: Option<Value>,
    attrs: &FieldAttrs<'_>,
    read: fn(&Value, &FieldAttrs<'_>) -> Option<T>,
    zero: fn() -> T,
) -> T {
    fields
        .get(handle)
        .and_then(|value| read(value, attrs))
        .or_else(|| default.as_ref().and_then(|value| read(value, attrs)))
        .unwrap_or_else(zero)
}

/// Writes a field's stored value.
pub fn write(fields: &mut Fields, handle: &str, value: Value) {
    fields.insert(handle.to_owned(), value);
}

// The derives emit, per field, a constant that reads `<T as SealedFieldValue>::INFO` and panics
// with its compile-time message where a rule does not hold. The panic sits in the generated code,
// spanned at the site's offending tokens; these functions only answer questions and never panic.

/// A `#[field(...)]` option that applies to some field types only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FieldOption {
    Required,
    Default,
    Min,
    Max,
    Multiline,
    Accept,
    LinkTypes,
    Allow,
    Deny,
    Headings,
}

/// Whether `option` applies to the field type.
#[must_use]
pub const fn allows(field: FieldInfo, option: FieldOption) -> bool {
    let collection = matches!(
        field.ty,
        FieldType::MultiSelect | FieldType::Blocks | FieldType::List
    ) || (field.multiple
        && matches!(field.ty, FieldType::Relation | FieldType::Asset));
    match option {
        FieldOption::Required => !matches!(field.ty, FieldType::Boolean | FieldType::Struct),
        FieldOption::Default => matches!(
            field.ty,
            FieldType::Text
                | FieldType::Number
                | FieldType::Boolean
                | FieldType::Select
                | FieldType::MultiSelect
        ),
        FieldOption::Min => collection || matches!(field.ty, FieldType::Number),
        FieldOption::Max => collection || matches!(field.ty, FieldType::Number | FieldType::Text),
        FieldOption::Multiline => matches!(field.ty, FieldType::Text),
        FieldOption::Accept => matches!(field.ty, FieldType::Asset),
        FieldOption::LinkTypes => matches!(field.ty, FieldType::Link | FieldType::RichText),
        FieldOption::Allow | FieldOption::Deny | FieldOption::Headings => {
            matches!(field.ty, FieldType::RichText)
        }
    }
}

/// Whether the field type can be `#[shared]`.
#[must_use]
pub const fn shareable(field: FieldInfo) -> bool {
    !matches!(
        field.ty,
        FieldType::RichText
            | FieldType::Embed
            | FieldType::Blocks
            | FieldType::Struct
            | FieldType::List
    )
}

/// Whether the field type can be `#[indexed]`.
#[must_use]
pub const fn indexable(field: FieldInfo) -> bool {
    !matches!(
        field.ty,
        FieldType::Link
            | FieldType::Embed
            | FieldType::Blocks
            | FieldType::Struct
            | FieldType::List
    )
}

/// A `number` or `select` field declared without `Option`: it always has a value.
#[must_use]
pub const fn needs_default(field: FieldInfo) -> bool {
    matches!(field.ty, FieldType::Number | FieldType::Select) && !field.nullable
}

/// A `text` field, the only type a title field may have.
#[must_use]
pub const fn is_text(field: FieldInfo) -> bool {
    matches!(field.ty, FieldType::Text)
}

/// A `relation` field.
#[must_use]
pub const fn is_relation(field: FieldInfo) -> bool {
    matches!(field.ty, FieldType::Relation)
}

/// A `relation` field declared with `Rel` without a type parameter, which needs `to(...)`.
#[must_use]
pub const fn untyped_relation(field: FieldInfo) -> bool {
    is_relation(field) && !field.typed_relation
}

/// A `relation` field declared with `Rel<T>`, on which `to(...)` is not allowed.
#[must_use]
pub const fn typed_relation(field: FieldInfo) -> bool {
    is_relation(field) && field.typed_relation
}

/// A `number` field: the only type whose `min` and `max` may be negative.
#[must_use]
pub const fn is_number(field: FieldInfo) -> bool {
    matches!(field.ty, FieldType::Number)
}

/// A decimal `number` field: the only type whose `min` and `max` may be decimal literals.
#[must_use]
pub const fn is_decimal(field: FieldInfo) -> bool {
    is_number(field) && field.decimal
}

/// A field group with a `#[shared]` or `#[indexed]` field, or a list of such groups: not allowed
/// inside a block.
#[must_use]
pub const fn keyed_in_block(field: FieldInfo) -> bool {
    field.keyed || field.item_keyed
}

/// A list of field groups with a `#[shared]` or `#[indexed]` field: not allowed anywhere.
#[must_use]
pub const fn keyed_list(field: FieldInfo) -> bool {
    field.item_keyed
}

/// A `list` field.
#[must_use]
pub const fn is_list(field: FieldInfo) -> bool {
    matches!(field.ty, FieldType::List)
}

/// A field type whose control fits a cell of the admin's table editor. A text must also be
/// single-line, which the derive reads from the field's options.
#[must_use]
pub const fn fits_cell(ty: FieldType) -> bool {
    matches!(
        ty,
        FieldType::Text
            | FieldType::Number
            | FieldType::Boolean
            | FieldType::DateTime
            | FieldType::Email
            | FieldType::Select
    )
}

/// The field type of a field group used as an embedded struct.
pub fn group_field<G: FieldGroup>(builder: &mut SchemaBuilder) -> FieldDescription {
    let group = builder.group::<G>();
    let empty = Value::Object(
        builder
            .group_fields(&group)
            .unwrap_or_default()
            .iter()
            .map(|field| (field.handle.clone(), field.default.clone()))
            .collect(),
    );
    FieldDescription {
        kind: FieldKind::Struct { group },
        empty,
    }
}

/// The value of an embedded struct of a stored object: readable when it is an object (the read
/// form), whose fields are read one by one.
pub fn read_group<G: FieldGroup>(value: &Value) -> Option<G> {
    value.as_object().map(G::from_fields)
}

/// The field type of an `Options` enum used without `Option`: a select field that is not
/// nullable. Its empty value is the first option (such a field declares a default).
pub fn select<E: Options>() -> FieldDescription {
    let options = E::options();
    let empty = options
        .first()
        .map_or(Value::Null, |option| Value::from(option.value.as_str()));
    FieldDescription {
        kind: FieldKind::Select {
            options,
            nullable: false,
        },
        empty,
    }
}

/// An option as a stored value.
pub fn option_value<E: Options>(option: &E) -> Value {
    Value::from(option.value())
}

/// The option of a stored value: a string equal to one of the option values (the read form of a
/// select).
pub fn read_option<E: Options>(value: &Value) -> Option<E> {
    crate::schema::document::read::option(value, E::from_value)
}

#[cfg(test)]
mod tests {
    use laravel::time::Timestamp;
    use laravel::time::civil::Date;

    use super::*;
    use crate::Seo;
    use crate::id::AssetId;
    use crate::schema::{AnyLeaf, Blocks, Email, Link, List, Rel, RichText};

    /// A content type, so that `Rel<Probe>` is a typed relation.
    #[derive(crate::ContentType)]
    struct Probe {
        title: String,
    }

    /// A field group with a keyed field.
    #[derive(crate::FieldGroup)]
    struct Keyed {
        #[indexed]
        code: String,
    }

    /// A field group that embeds a keyed one.
    #[derive(crate::FieldGroup)]
    struct Outer {
        inner: Keyed,
    }

    #[derive(crate::Options)]
    enum Mode {
        Fast,
    }

    #[derive(crate::Block)]
    struct Note {
        text: String,
    }

    #[derive(crate::BlockSet)]
    enum Set {
        Note(Note),
    }

    fn info<T: SealedFieldValue>() -> FieldInfo {
        T::INFO
    }

    /// Every field type, by name.
    fn every_type() -> Vec<(&'static str, FieldInfo)> {
        vec![
            ("text", info::<String>()),
            ("rich-text", info::<RichText>()),
            ("integer", info::<i64>()),
            ("optional integer", info::<Option<i64>>()),
            ("decimal", info::<f64>()),
            ("optional decimal", info::<Option<f64>>()),
            ("boolean", info::<bool>()),
            ("date-time", info::<Option<Timestamp>>()),
            ("date", info::<Option<Date>>()),
            ("email", info::<Option<Email>>()),
            ("select", info::<Mode>()),
            ("optional select", info::<Option<Mode>>()),
            ("multi-select", info::<Vec<Mode>>()),
            ("relation", info::<Option<Rel<Probe>>>()),
            ("relations", info::<Vec<Rel<Probe>>>()),
            ("relation to several", info::<Option<Rel<AnyLeaf>>>()),
            ("asset", info::<Option<AssetId>>()),
            ("assets", info::<Vec<AssetId>>()),
            ("link", info::<Option<Link>>()),
            ("blocks", info::<Blocks<Set>>()),
            ("struct", info::<Seo>()),
            ("list", info::<List<Seo>>()),
        ]
    }

    /// The names of the field types for which `check` holds.
    fn holding(check: impl Fn(FieldInfo) -> bool) -> Vec<&'static str> {
        every_type()
            .into_iter()
            .filter(|(_, field)| check(*field))
            .map(|(name, _)| name)
            .collect()
    }

    #[test]
    fn the_options_apply_to_the_types_of_the_table_of_2_5() {
        let allowed = |option| holding(move |field| allows(field, option));
        assert_eq!(
            holding(|field| !allows(field, FieldOption::Required)),
            ["boolean", "struct"]
        );
        assert_eq!(
            allowed(FieldOption::Default),
            [
                "text",
                "integer",
                "optional integer",
                "decimal",
                "optional decimal",
                "boolean",
                "select",
                "optional select",
                "multi-select"
            ]
        );
        assert_eq!(
            allowed(FieldOption::Min),
            [
                "integer",
                "optional integer",
                "decimal",
                "optional decimal",
                "multi-select",
                "relations",
                "assets",
                "blocks",
                "list"
            ]
        );
        assert_eq!(
            allowed(FieldOption::Max),
            [
                "text",
                "integer",
                "optional integer",
                "decimal",
                "optional decimal",
                "multi-select",
                "relations",
                "assets",
                "blocks",
                "list"
            ]
        );
        assert_eq!(allowed(FieldOption::Multiline), ["text"]);
        assert_eq!(allowed(FieldOption::Accept), ["asset", "assets"]);
        assert_eq!(allowed(FieldOption::LinkTypes), ["rich-text", "link"]);
        for option in [FieldOption::Allow, FieldOption::Deny, FieldOption::Headings] {
            assert_eq!(allowed(option), ["rich-text"]);
        }
    }

    #[test]
    fn shared_and_indexed_follow_section_2_5() {
        assert_eq!(
            holding(|field| !shareable(field)),
            ["rich-text", "blocks", "struct", "list"]
        );
        assert_eq!(
            holding(|field| !indexable(field)),
            ["link", "blocks", "struct", "list"]
        );
    }

    #[test]
    fn numbers_and_selects_without_option_need_a_default() {
        assert_eq!(holding(needs_default), ["integer", "decimal", "select"]);
        assert_eq!(holding(is_decimal), ["decimal", "optional decimal"]);
        assert_eq!(holding(is_text), ["text"]);
    }

    #[test]
    fn a_relation_without_a_type_parameter_needs_to() {
        assert_eq!(holding(untyped_relation), ["relation to several"]);
        assert_eq!(holding(typed_relation), ["relation", "relations"]);
        assert!(untyped_relation(info::<Vec<Rel>>()));
    }

    #[test]
    fn keyed_groups_are_found_through_embedded_groups() {
        assert!(info::<Keyed>().keyed);
        assert!(info::<Outer>().keyed);
        assert!(!info::<Seo>().keyed);
        assert!(keyed_list(info::<List<Outer>>()));
        assert!(!keyed_list(info::<Outer>()));
        assert!(keyed_in_block(info::<Outer>()));
        assert!(keyed_in_block(info::<List<Keyed>>()));
        assert!(!keyed_in_block(info::<List<Seo>>()));
        assert_eq!(holding(keyed_in_block), Vec::<&str>::new());
    }
}
