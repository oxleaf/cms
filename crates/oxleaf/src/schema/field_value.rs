//! The sealed traits of the Rust types a field may have.
//!
//! The `.stderr` snapshots of the compile-fail cases quote this file and no other file of
//! `crates/oxleaf/src`, so these stay exactly as they are:
//!
//! - the line `pub trait FieldValue: SealedFieldValue {}` (quoted when a site implements
//!   `FieldValue`);
//! - the `message`, `label` and `note` texts of both `#[diagnostic::on_unimplemented]` attributes;
//! - the names `FieldValue` and `SealedFieldValue` and the path `oxleaf::__private`, which the
//!   compiler prints.
//!
//! New items go inside `SealedFieldValue`, with or without a default: a site's `impl FieldValue for
//! X {}` fails on the `SealedFieldValue` bound before any item is looked at, so new items do not
//! change its error. The messages of the derives' other rules live in
//! `crates/oxleaf-macros/src/message.rs` under the same rule.
//!
//! The derives of `oxleaf-macros` reach every item through `<T as SealedFieldValue>::…` paths,
//! never through a function with a `T: FieldValue` bound: a Rust type that is not a field type then
//! gives one error at the field's type in the site's file, and no diagnostic quotes another line of
//! this crate. The name `SealedFieldValue` is chosen to be unique among the dependencies: a trait
//! of the same name that the type implements would add a note naming that dependency.
//!
//! Only `oxleaf` implements the traits, and the derives of `Options` and `FieldGroup` for the
//! site's own enums and structs: a site cannot add a field type.

use serde_json::Value;

use super::builder::SchemaBuilder;
use super::description::{AssetKind, FieldKind, FieldType, LinkType};

/// Implemented only inside `oxleaf` for the Rust types a field may have (and by the derives of
/// `Options` and `FieldGroup`). Through its supertrait it describes the field type and reads and
/// writes its stored value.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an Oxleaf field type: custom field types are not supported",
    label = "not an Oxleaf field type",
    note = "the Rust type of a field selects its field type; the implementors of `oxleaf::schema::FieldValue` are the types"
)]
pub trait FieldValue: SealedFieldValue {}

/// The supertrait that seals [`FieldValue`] and holds what a field type says about itself. It is
/// public only so that the derives can name it (`oxleaf::__private::SealedFieldValue`).
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an Oxleaf field type: custom field types are not supported",
    label = "not an Oxleaf field type",
    note = "the Rust type of a field selects its field type; the implementors of `oxleaf::schema::FieldValue` are the types"
)]
pub trait SealedFieldValue: Sized + Send + Sync + 'static {
    /// The field type.
    const TYPE: FieldType;
    /// A `number` or `select` field declared with `Option`.
    const NULLABLE: bool = false;
    /// A decimal `number` field (`f64`).
    const DECIMAL: bool = false;
    /// A `relation` or `asset` field declared with `Vec`.
    const MULTIPLE: bool = false;
    /// A field group that has a `#[shared]` or `#[indexed]` field, its own or in a group it embeds.
    const KEYED: bool = false;
    /// A list whose item group is [`KEYED`](Self::KEYED).
    const ITEM_KEYED: bool = false;
    /// A field group whose fields each fit a cell of the admin's table editor.
    const CELLS: bool = false;
    /// A list whose item group has only [`CELLS`](Self::CELLS).
    const ITEM_CELLS: bool = false;
    /// A relation declared with `Rel<T>` for a content type `T`, not with `Rel` (`AnyLeaf`).
    const TYPED_RELATION: bool = false;
    /// All of the above, for the compile-time checks of the derives.
    const INFO: FieldInfo = FieldInfo {
        ty: Self::TYPE,
        nullable: Self::NULLABLE,
        decimal: Self::DECIMAL,
        multiple: Self::MULTIPLE,
        keyed: Self::KEYED,
        item_keyed: Self::ITEM_KEYED,
        item_cells: Self::ITEM_CELLS,
        typed_relation: Self::TYPED_RELATION,
    };

    /// What `#[field(default = <expr>)]` takes: `<expr>` is borrowed as `&DefaultArg`. Types that
    /// take no default have [`NoDefault`], which accepts any value, so that a `default` on such a
    /// field gives the derive's own error rather than a type mismatch.
    type DefaultArg: ?Sized;

    /// The field kind with its options, and the type's empty value in the stored shape. Describes
    /// the blocks and field groups the type reaches.
    fn __describe(builder: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription;

    /// A declared default in the stored shape.
    fn __default(value: &Self::DefaultArg) -> Value;

    /// The typed value of a stored value; `None` when the value does not have the stored shape.
    fn __read(value: &Value) -> Option<Self>;

    /// The typed value of a stored value of a field declared with `attrs` (what `from_fields`
    /// calls); `None` when the value does not have the stored shape. The same as
    /// [`__read`](Self::__read), except for a type whose read form depends on the field's options:
    /// rich text is sanitized for the field's profile.
    fn __read_field(value: &Value, _: &FieldAttrs<'_>) -> Option<Self> {
        Self::__read(value)
    }

    /// The typed empty value, for a field whose stored value and default are both unreadable.
    fn __zero() -> Self;

    /// The stored value.
    fn __write(&self) -> Value;
}

/// What the compile-time checks of the derives know of a field type.
#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FieldInfo {
    pub ty: FieldType,
    pub nullable: bool,
    pub decimal: bool,
    pub multiple: bool,
    pub keyed: bool,
    pub item_keyed: bool,
    pub item_cells: bool,
    pub typed_relation: bool,
}

/// The default argument of a field type that takes no `default`. A `default` on such a field
/// never reaches [`SealedFieldValue::__default`]: the derive's check rejects it at compile time.
#[doc(hidden)]
pub type NoDefault = dyn core::any::Any;

/// The `#[field(...)]` options a field type reads to describe itself. The derive fills it.
#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FieldAttrs<'a> {
    pub multiline: bool,
    pub monospace: bool,
    /// `full` on a relation: its targets resolve with all their fields in props.
    pub full: bool,
    /// `table` on a list: the admin edits it as a table.
    pub table: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// The handles of `to(A, B)`.
    pub to: &'a [&'a str],
    pub accept: &'a [AssetKind],
    pub link_types: Option<&'a [LinkType]>,
    pub allow: &'a [&'a str],
    pub deny: &'a [&'a str],
    pub headings: Option<&'a [u8]>,
}

impl FieldAttrs<'static> {
    /// No option set.
    pub const DEFAULT: FieldAttrs<'static> = FieldAttrs {
        multiline: false,
        monospace: false,
        full: false,
        table: false,
        min: None,
        max: None,
        to: &[],
        accept: &[],
        link_types: None,
        allow: &[],
        deny: &[],
        headings: None,
    };
}

/// What a field type says about itself for the description.
#[doc(hidden)]
#[derive(Clone, PartialEq, Debug)]
pub struct FieldDescription {
    pub kind: FieldKind,
    /// The type's empty value in the stored shape: the default of a field without `default`.
    pub empty: Value,
}
