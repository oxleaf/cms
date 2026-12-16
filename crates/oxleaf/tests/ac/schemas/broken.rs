//! The test extensions of the admin resources: `Broken`, whose variants each break one boot check of
//! a resource description, and `Zeta`, a second extension with one resource.
//!
//! - [`Broken`] (`BrokenWith<BROKEN>`): namespace `broken`, label "Broken"; the capability
//!   `broken.items.view` (install-wide); the reads `broken_item_list` (paged; items `{ id, name }`;
//!   inputs `q`, `page`, `leaf`) and `broken_item_get` (input `item`), which return fixed rows; the
//!   action `CreateItem` (`broken_item_create`; inputs `name`, `tag` and `tags`),
//!   which validates and returns without writing; the resource `broken.items` over `broken_item_list` with the column `name`; in the
//!   slot variants, a leaf slot `items` that one boot check refuses.
//! - [`Zeta`]: namespace `zeta`, the capability `zeta.notes.view`, the read `zeta_note_list`
//!   (paged) and the resource `zeta.notes`.
//!
//! Every label has English and Dutch, except in the variations that leave Dutch out on purpose.

use oxleaf::Error;
use oxleaf::action::{Action, ActionCx, ActionMeta, Outcome, Permission, Read, ReadCx, ReadMeta};
use oxleaf::admin::resource::{
    Column, Control, Detail, Filter, Form, FormField, LeafSlot, Options, Ref, Resource, Table, Text,
};
use oxleaf::prelude::*;
use oxleaf::query::Page;
use oxleaf::schema::FieldType;
use serde::{Deserialize, Serialize};

use super::action_lab_ext::both;

/// `broken.items.view`: install-wide.
pub const ITEMS_VIEW: ExtensionCapability = ExtensionCapability::install("broken.items.view");

/// The test extension `Broken` with a resource that boots.
pub type Broken = BrokenWith<BROKEN>;

/// `Broken` itself: its resource boots.
pub const BROKEN: u8 = 0;
/// The index reads `broken_nope_list`.
pub const UNKNOWN_READ: u8 = 1;
/// The create form dispatches `broken_nope_create`.
pub const UNKNOWN_ACTION: u8 = 2;
/// The index reads `broken_item_get`, which is not paged.
pub const NOT_PAGED: u8 = 3;
/// A column on the member `nmae`.
pub const BAD_MEMBER: u8 = 4;
/// A form field with the input `colour`.
pub const BAD_INPUT: u8 = 5;
/// The resource is named `Items`.
pub const BAD_NAME: u8 = 6;
/// Two resources named `items`.
pub const DUPLICATE: u8 = 7;
/// A form field of type `rich-text`.
pub const RICH_TEXT: u8 = 8;
/// A column header `Label::new("Name")`, without Dutch.
pub const HEADER_WITHOUT_NL: u8 = 9;
/// The capability's label `Label::new("View items")`, without Dutch.
pub const CAPABILITY_WITHOUT_NL: u8 = 10;
/// A combobox filter `leaf` over the Oxleaf read `leaf_search`.
pub const LEAF_FILTER: u8 = 11;
/// A row control that dispatches the Oxleaf action `leaf_delete`.
pub const LEAF_DELETE: u8 = 12;
/// A leaf slot `items` on the content type `product`, which the schema does not register.
pub const SLOT_UNKNOWN_TYPE: u8 = 13;
/// A leaf slot `items` that shows the resource `nope`.
pub const SLOT_UNKNOWN_RESOURCE: u8 = 14;
/// A leaf slot `items` whose leaf input is `parent`, which `broken_item_list` does not take.
pub const SLOT_UNKNOWN_INPUT: u8 = 15;
/// A create form with a list field `tags` whose item field is of type `rich-text`.
pub const NESTED_RICH_TEXT: u8 = 16;
/// A create form with a list field `tags` whose item field has the input `colour`.
pub const NESTED_BAD_INPUT: u8 = 17;
/// A detail over `broken_item_get` whose key input is `id`.
pub const BAD_KEY_INPUT: u8 = 18;
/// A row control that sends `colour` to `broken_item_create`.
pub const BAD_CONTROL_INPUT: u8 = 19;
/// A filter over `broken_item_list` whose options take their label from the member `title`.
pub const BAD_OPTIONS_MEMBER: u8 = 20;
/// A filter whose options are the enumeration family `colour`.
pub const UNKNOWN_ENUM: u8 = 21;
/// A create control that narrows to self-service, which `broken_item_create` does not need.
pub const CREATE_NEEDS: u8 = 22;
/// A detail header control that reads the row member `name`.
pub const ROW_IN_DETAIL: u8 = 23;
/// An index row control that reads the record member `name`.
pub const RECORD_IN_INDEX: u8 = 24;
/// A create form with a struct field `tag` whose member is `label`.
pub const VALID_STRUCT: u8 = 25;

/// `Broken` and its variants: each `V` is another Rust type.
pub struct BrokenWith<const V: u8>;

fn items(name: &'static str, header: Text) -> Resource {
    Resource::new(name, both("Items"))
        .needs([Permission::Capability(ITEMS_VIEW.into())])
        .index(Table::read("broken_item_list").column(Column::text("name", header)))
}

impl<const V: u8> Extension for BrokenWith<V> {
    const NAMESPACE: &'static str = "broken";
    const VERSION: &'static str = "0.0.1";

    fn label() -> Label {
        both("Broken")
    }

    fn register(ext: &mut ExtensionBuilder) {
        let capability = if V == CAPABILITY_WITHOUT_NL {
            Label::new("View items")
        } else {
            both("View items")
        };
        ext.capability(ITEMS_VIEW, capability)
            .read::<ItemList>()
            .read::<ItemGet>()
            .action::<CreateItem>();
        let header: Text = if V == HEADER_WITHOUT_NL {
            Label::new("Name").into()
        } else {
            both("Name").into()
        };
        let base = items("items", header);
        let create = || Form::create("broken_item_create").dialog(both("Add item"));
        let leaf_filter = |options: Options| {
            Resource::new("items", both("Items"))
                .needs([Permission::Capability(ITEMS_VIEW.into())])
                .index(
                    Table::read("broken_item_list")
                        .column(Column::text("name", both("Name")))
                        .filter(Filter::combobox("leaf", both("Leaf"), options)),
                )
        };
        let copy =
            |name: Ref| Control::dispatch("broken_item_create", both("Copy")).input("name", name);
        let resource = match V {
            VALID_STRUCT => base.create(create().field(
                FormField::of(FieldType::Struct, "tag", both("Tag")).items([FormField::of(
                    FieldType::Text,
                    "label",
                    both("Label"),
                )]),
            )),
            NESTED_RICH_TEXT => base.create(create().field(
                FormField::of(FieldType::List, "tags", both("Tags")).items([FormField::of(
                    FieldType::RichText,
                    "label",
                    both("Label"),
                )]),
            )),
            NESTED_BAD_INPUT => base.create(create().field(
                FormField::of(FieldType::List, "tags", both("Tags")).items([FormField::of(
                    FieldType::Text,
                    "colour",
                    both("Colour"),
                )]),
            )),
            BAD_KEY_INPUT => base
                .detail(Detail::read("broken_item_get", "id"))
                .title("name"),
            BAD_CONTROL_INPUT => Resource::new("items", both("Items"))
                .needs([Permission::Capability(ITEMS_VIEW.into())])
                .index(
                    Table::read("broken_item_list")
                        .column(Column::text("name", both("Name")))
                        .row_control(
                            Control::dispatch("broken_item_create", both("Copy"))
                                .input("colour", Ref::Row("name")),
                        ),
                ),
            BAD_OPTIONS_MEMBER => leaf_filter(Options::Read {
                name: "broken_item_list",
                input: Vec::new(),
                value: "id",
                label: "title",
            }),
            UNKNOWN_ENUM => leaf_filter(Options::Enum("colour")),
            CREATE_NEEDS => Resource::new("items", both("Items"))
                .needs([Permission::Capability(ITEMS_VIEW.into())])
                .index(
                    Table::read("broken_item_list")
                        .column(Column::text("name", both("Name")))
                        .header_control(Control::create().needs([Permission::SelfService])),
                )
                .create(create()),
            ROW_IN_DETAIL => base
                .detail(
                    Detail::read("broken_item_get", "item").header_control(copy(Ref::Row("name"))),
                )
                .title("name"),
            RECORD_IN_INDEX => Resource::new("items", both("Items"))
                .needs([Permission::Capability(ITEMS_VIEW.into())])
                .index(
                    Table::read("broken_item_list")
                        .column(Column::text("name", both("Name")))
                        .row_control(copy(Ref::Record("name"))),
                ),
            UNKNOWN_READ => Resource::new("items", both("Items"))
                .needs([Permission::Capability(ITEMS_VIEW.into())])
                .index(Table::read("broken_nope_list").column(Column::text("name", both("Name")))),
            UNKNOWN_ACTION => {
                base.create(Form::create("broken_nope_create").dialog(both("Add item")))
            }
            NOT_PAGED => Resource::new("items", both("Items"))
                .needs([Permission::Capability(ITEMS_VIEW.into())])
                .index(Table::read("broken_item_get").column(Column::text("name", both("Name")))),
            BAD_MEMBER => Resource::new("items", both("Items"))
                .needs([Permission::Capability(ITEMS_VIEW.into())])
                .index(Table::read("broken_item_list").column(Column::text("nmae", both("Name")))),
            BAD_INPUT => base.create(
                Form::create("broken_item_create")
                    .dialog(both("Add item"))
                    .field(FormField::of(FieldType::Text, "colour", both("Colour"))),
            ),
            BAD_NAME => items("Items", both("Name").into()),
            RICH_TEXT => base.create(
                Form::create("broken_item_create")
                    .dialog(both("Add item"))
                    .field(FormField::of(FieldType::RichText, "name", both("Name"))),
            ),
            LEAF_FILTER => Resource::new("items", both("Items"))
                .needs([Permission::Capability(ITEMS_VIEW.into())])
                .index(
                    Table::read("broken_item_list")
                        .column(Column::text("name", both("Name")))
                        .filter(Filter::combobox(
                            "leaf",
                            both("Leaf"),
                            Options::Read {
                                name: "leaf_search",
                                input: Vec::new(),
                                value: "leaf",
                                label: "title",
                            },
                        )),
                ),
            LEAF_DELETE => Resource::new("items", both("Items"))
                .needs([Permission::Capability(ITEMS_VIEW.into())])
                .index(
                    Table::read("broken_item_list")
                        .column(Column::text("name", both("Name")))
                        .row_control(
                            Control::dispatch("leaf_delete", both("Delete"))
                                .input("leaf", Ref::Row("id")),
                        ),
                ),
            _ => base
                .detail(Detail::read("broken_item_get", "item"))
                .title("name"),
        };
        ext.resource(resource);
        if V == DUPLICATE {
            ext.resource(items("items", both("Name").into()));
        }
        let slot = LeafSlot::tab("items", both("Items")).content_types(&["article"]);
        match V {
            SLOT_UNKNOWN_TYPE => {
                ext.leaf_slot(
                    LeafSlot::tab("items", both("Items"))
                        .content_types(&["product"])
                        .resource("items"),
                );
            }
            SLOT_UNKNOWN_RESOURCE => {
                ext.leaf_slot(slot.resource("nope"));
            }
            SLOT_UNKNOWN_INPUT => {
                ext.leaf_slot(slot.resource("items").leaf_input("parent"));
            }
            _ => {}
        }
    }
}

/// One item of `broken_item_list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct Item {
    pub id: String,
    pub name: String,
}

/// The read `broken_item_list`: two fixed items.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemList {
    pub q: Option<String>,
    pub page: Option<u32>,
    pub leaf: Option<String>,
}

impl Read for ItemList {
    type Output = Page<Item>;
    const META: ReadMeta = ReadMeta {
        name: "broken_item_list",
        struct_name: "ItemList",
        title: "List items",
        description: "Lists two fixed items. A test read of the extension Broken.",
        needs: &[Permission::Capability(Capability::Extension(ITEMS_VIEW))],
        user_only: false,
        cli: false,
        mcp: false,
    };

    async fn run(self, _cx: &ReadCx<'_>) -> Result<Page<Item>, Error> {
        let items = vec![
            Item {
                id: "i1".into(),
                name: "First".into(),
            },
            Item {
                id: "i2".into(),
                name: "Second".into(),
            },
        ];
        Ok(Page {
            total: 2,
            page: self.page.unwrap_or(1),
            per_page: 50,
            items,
        })
    }
}

/// The read `broken_item_get`: one fixed item.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemGet {
    pub item: String,
}

impl Read for ItemGet {
    type Output = Item;
    const META: ReadMeta = ReadMeta {
        name: "broken_item_get",
        struct_name: "ItemGet",
        title: "Get an item",
        description: "Returns one fixed item. A test read of the extension Broken.",
        needs: &[Permission::Capability(Capability::Extension(ITEMS_VIEW))],
        user_only: false,
        cli: false,
        mcp: false,
    };

    async fn run(self, _cx: &ReadCx<'_>) -> Result<Item, Error> {
        Ok(Item {
            id: self.item,
            name: "First".into(),
        })
    }
}

/// The action `CreateItem` (`broken_item_create`): validates and returns without writing.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateItem {
    pub name: String,
    pub tag: Option<Tag>,
    /// Tags with a label each, for the list field of the form variants.
    pub tags: Option<Vec<Tag>>,
}

/// One tag of [`CreateItem`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Tag {
    pub label: String,
}

impl Action for CreateItem {
    type Output = Item;
    const META: ActionMeta = ActionMeta {
        name: "CreateItem",
        wire_name: "broken_item_create",
        audit_code: "created",
        event: "ItemCreated",
        title: "Create an item",
        description: "Validates an item and writes nothing. A test action of the extension Broken.",
        needs: &[Permission::Capability(Capability::Extension(ITEMS_VIEW))],
        user_only: false,
        cli: false,
        mcp: false,
        destructive: false,
    };

    async fn authorize(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, _cx: &mut ActionCx<'_>) -> Result<Outcome<Item>, Error> {
        Ok(Outcome::unchanged(Item {
            id: "new".into(),
            name: self.name,
        }))
    }
}

/// `zeta.notes.view`: install-wide.
pub const NOTES_VIEW: ExtensionCapability = ExtensionCapability::install("zeta.notes.view");

/// The test extension `Zeta`.
pub struct Zeta;

impl Extension for Zeta {
    const NAMESPACE: &'static str = "zeta";
    const VERSION: &'static str = "0.0.1";

    fn label() -> Label {
        both("Zeta")
    }

    fn register(ext: &mut ExtensionBuilder) {
        ext.capability(NOTES_VIEW, both("View notes"))
            .read::<NoteList>()
            .resource(
                Resource::new("notes", both("Notes"))
                    .needs([Permission::Capability(NOTES_VIEW.into())])
                    .index(
                        Table::read("zeta_note_list").column(Column::text("name", both("Name"))),
                    ),
            );
    }
}

/// The read `zeta_note_list`: one fixed note.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoteList {
    pub page: Option<u32>,
}

impl Read for NoteList {
    type Output = Page<Item>;
    const META: ReadMeta = ReadMeta {
        name: "zeta_note_list",
        struct_name: "NoteList",
        title: "List notes",
        description: "Lists one fixed note. A test read of the extension Zeta.",
        needs: &[Permission::Capability(Capability::Extension(NOTES_VIEW))],
        user_only: false,
        cli: false,
        mcp: false,
    };

    async fn run(self, _cx: &ReadCx<'_>) -> Result<Page<Item>, Error> {
        Ok(Page {
            total: 1,
            page: self.page.unwrap_or(1),
            per_page: 50,
            items: vec![Item {
                id: "n1".into(),
                name: "Note".into(),
            }],
        })
    }
}
