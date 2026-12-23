//! The schema description: its definition types, content type properties, panels in the
//! description and the canonical JSON form.

use serde_json::{Map, Value};

use super::label::Label;
use super::rich_text::{RichTextCatalog, RichTextProfile};

/// The version of the canonical JSON form: its member `oxleaf_schema`.
pub(crate) const SCHEMA_VERSION: u64 = 1;

/// The runtime schema description: built once at boot from the registered content types and the
/// panels of every site group, immutable afterwards, and shared as `Arc<SchemaDescription>`
/// through the app container. Everything outside the generated code reads the content model only
/// through it.
#[derive(Clone, PartialEq, Debug)]
pub struct SchemaDescription {
    /// Sorted by handle.
    pub(crate) content_types: Vec<ContentTypeDef>,
    /// Sorted by handle.
    pub(crate) blocks: Vec<BlockDef>,
    /// Sorted by handle.
    pub(crate) groups: Vec<GroupDef>,
    /// Every site group in declaration order.
    pub(crate) panels: Vec<SiteGroupPanels>,
    pub(crate) rich_text: RichTextCatalog,
}

/// The panels of one site group: its sections, and the panels across them in declaration order.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct SiteGroupPanels {
    pub(crate) site_group: String,
    pub(crate) sections: Vec<PanelSection>,
    pub(crate) panels: Vec<PanelDef>,
}

impl SiteGroupPanels {
    pub(crate) fn new(site_group: String, sections: Vec<PanelSection>) -> SiteGroupPanels {
        let panels = sections
            .iter()
            .flat_map(|section| section.panels.iter().cloned())
            .collect();
        SiteGroupPanels {
            site_group,
            sections,
            panels,
        }
    }
}

impl SchemaDescription {
    /// A description from its parts; sorts the content types, blocks and groups by handle.
    pub(crate) fn from_parts(
        mut content_types: Vec<ContentTypeDef>,
        mut blocks: Vec<BlockDef>,
        mut groups: Vec<GroupDef>,
        panels: Vec<SiteGroupPanels>,
    ) -> SchemaDescription {
        content_types.sort_by(|a, b| a.handle.cmp(&b.handle));
        blocks.sort_by(|a, b| a.handle.cmp(&b.handle));
        groups.sort_by(|a, b| a.handle.cmp(&b.handle));
        SchemaDescription {
            content_types,
            blocks,
            groups,
            panels,
            rich_text: RichTextCatalog::default(),
        }
    }

    /// The content types, sorted by handle.
    #[must_use]
    pub fn content_types(&self) -> &[ContentTypeDef] {
        &self.content_types
    }

    /// The content type with this handle; `None` when the description has none.
    #[must_use]
    pub fn content_type(&self, handle: &str) -> Option<&ContentTypeDef> {
        self.content_types.iter().find(|def| def.handle == handle)
    }

    /// The blocks, sorted by handle.
    #[must_use]
    pub fn blocks(&self) -> &[BlockDef] {
        &self.blocks
    }

    /// The block with this handle; `None` when the description has none.
    #[must_use]
    pub fn block(&self, handle: &str) -> Option<&BlockDef> {
        self.blocks.iter().find(|def| def.handle == handle)
    }

    /// The field groups, sorted by handle.
    #[must_use]
    pub fn groups(&self) -> &[GroupDef] {
        &self.groups
    }

    /// The field group with this handle; `None` when the description has none.
    #[must_use]
    pub fn group(&self, handle: &str) -> Option<&GroupDef> {
        self.groups.iter().find(|def| def.handle == handle)
    }

    /// The panels of a site group in declaration order across its sections; empty for a site
    /// group the description does not know.
    #[must_use]
    pub fn panels(&self, site_group: &str) -> &[PanelDef] {
        self.site_group_panels(site_group)
            .map_or(&[], |group| group.panels.as_slice())
    }

    /// The panel sections of a site group, in the order of its `panels` calls.
    #[must_use]
    pub fn panel_sections(&self, site_group: &str) -> &[PanelSection] {
        self.site_group_panels(site_group)
            .map_or(&[], |group| group.sections.as_slice())
    }

    fn site_group_panels(&self, site_group: &str) -> Option<&SiteGroupPanels> {
        self.panels
            .iter()
            .find(|group| group.site_group == site_group)
    }

    /// The rich text catalogue: the mark order and the URL schemes.
    #[must_use]
    pub fn rich_text(&self) -> &RichTextCatalog {
        &self.rich_text
    }

    /// The canonical JSON form: two-space indentation, `\n` line ends, one `\n` after the closing
    /// brace. The optional hints (`monospace` on text, `full` on a relation, `table` on a list)
    /// are omitted unless enabled. Building the description twice from the same code yields the same bytes.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut json =
            serde_json::to_string_pretty(&self.to_value()).expect("a JSON value always serializes");
        json.push('\n');
        json
    }

    /// The canonical form as a JSON value, members in the canonical order.
    #[must_use]
    pub fn to_value(&self) -> Value {
        object([
            ("oxleaf_schema", Value::from(SCHEMA_VERSION)),
            (
                "content_types",
                Value::Array(
                    self.content_types
                        .iter()
                        .map(ContentTypeDef::to_value)
                        .collect(),
                ),
            ),
            (
                "blocks",
                Value::Array(self.blocks.iter().map(BlockDef::to_value).collect()),
            ),
            (
                "groups",
                Value::Array(self.groups.iter().map(GroupDef::to_value).collect()),
            ),
            (
                "panels",
                Value::Array(
                    self.panels
                        .iter()
                        .map(|group| {
                            object([
                                ("site_group", Value::from(group.site_group.as_str())),
                                (
                                    "sections",
                                    Value::Array(
                                        group.sections.iter().map(PanelSection::to_value).collect(),
                                    ),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("rich_text", self.rich_text.to_value()),
        ])
    }

    /// Whether a leaf of content type `child` may be created or moved under `parent`: false for a
    /// content type the description does not know; under the tree root exactly the routable types;
    /// under `/_data` exactly the non-routable ones; under a leaf the types its content type lists
    /// in `children`.
    #[must_use]
    pub fn allows_child(&self, parent: ParentKind<'_>, child: &str) -> bool {
        let Some(child) = self.content_type(child) else {
            return false;
        };
        match parent {
            ParentKind::TreeRoot => child.routable,
            ParentKind::DataRoot => !child.routable,
            ParentKind::Leaf(parent) => self
                .content_type(parent)
                .is_some_and(|parent| parent.children.contains(&child.handle)),
        }
    }
}

/// What a child would hang under, for [`SchemaDescription::allows_child`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ParentKind<'a> {
    /// The place of the leaf at path `/`.
    TreeRoot,
    /// Directly under the `/_data` system node.
    DataRoot,
    /// Under a leaf of this content type (its handle).
    Leaf(&'a str),
}

/// A content type: a block that starts a leaf.
#[derive(Clone, PartialEq, Debug)]
pub struct ContentTypeDef {
    /// The content type's handle, unique among the content types.
    pub handle: String,
    /// The singular name the admin shows for the type.
    pub label: Label,
    /// The plural name the admin shows for the type.
    pub label_plural: Label,
    /// The name of the icon the admin shows for the type; `None` when the type declares none.
    pub icon: Option<String>,
    /// Whether a leaf of this type has its own URL on the site. A leaf of a non-routable type lives
    /// under the `/_data` system node.
    pub routable: bool,
    /// The allowed child types, in declaration order.
    pub children: Vec<String>,
    /// The handle of the title field.
    pub title: String,
    /// The page a routable type renders with; `None` for a non-routable type.
    pub page: Option<String>,
    /// Where a leaf of this type previews.
    pub preview: PreviewTarget,
    /// The tabs of the type's form, in declaration order; empty for a form without tabs.
    pub tabs: Vec<TabDef>,
    /// The fields: the implicit title field first when there is one, then the declared fields in
    /// declaration order.
    pub fields: Vec<FieldDef>,
}

impl ContentTypeDef {
    /// The field with this handle; `None` when the content type has none.
    #[must_use]
    pub fn field(&self, handle: &str) -> Option<&FieldDef> {
        self.fields.iter().find(|field| field.handle == handle)
    }

    fn to_value(&self) -> Value {
        object([
            ("handle", Value::from(self.handle.as_str())),
            ("label", self.label.to_value()),
            ("label_plural", self.label_plural.to_value()),
            ("icon", optional_string(self.icon.as_deref())),
            ("routable", Value::Bool(self.routable)),
            ("children", strings(&self.children)),
            ("title", Value::from(self.title.as_str())),
            ("page", optional_string(self.page.as_deref())),
            ("preview", self.preview.to_value()),
            (
                "tabs",
                Value::Array(self.tabs.iter().map(TabDef::to_value).collect()),
            ),
            ("fields", fields(&self.fields)),
        ])
    }
}

/// A tab of a content type's form.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TabDef {
    /// The tab's handle, unique within its content type.
    pub handle: String,
    /// The tab's name in the form.
    pub label: Label,
}

impl TabDef {
    fn to_value(&self) -> Value {
        object([
            ("handle", Value::from(self.handle.as_str())),
            ("label", self.label.to_value()),
        ])
    }
}

/// A block.
#[derive(Clone, PartialEq, Debug)]
pub struct BlockDef {
    /// The block's handle, unique among the blocks.
    pub handle: String,
    /// The singular name the admin shows for the block.
    pub label: Label,
    /// The plural name the admin shows for the block.
    pub label_plural: Label,
    /// The picker's one-line description.
    pub help: Option<Label>,
    /// The name of the icon the block picker shows; `None` when the block declares none.
    pub icon: Option<String>,
    /// The block's fields, in declaration order.
    pub fields: Vec<FieldDef>,
}

impl BlockDef {
    /// The field with this handle; `None` when the block has none.
    #[must_use]
    pub fn field(&self, handle: &str) -> Option<&FieldDef> {
        self.fields.iter().find(|field| field.handle == handle)
    }

    fn to_value(&self) -> Value {
        object([
            ("handle", Value::from(self.handle.as_str())),
            ("label", self.label.to_value()),
            ("label_plural", self.label_plural.to_value()),
            ("help", optional_label(self.help.as_ref())),
            ("icon", optional_string(self.icon.as_deref())),
            ("fields", fields(&self.fields)),
        ])
    }
}

/// A field group: an embedded struct or the item of a list of structs.
#[derive(Clone, PartialEq, Debug)]
pub struct GroupDef {
    /// The field group's handle, unique among the field groups.
    pub handle: String,
    /// The field group's name.
    pub label: Label,
    /// The field group's fields, in declaration order.
    pub fields: Vec<FieldDef>,
}

impl GroupDef {
    /// The field with this handle; `None` when the field group has none.
    #[must_use]
    pub fn field(&self, handle: &str) -> Option<&FieldDef> {
        self.fields.iter().find(|field| field.handle == handle)
    }

    fn to_value(&self) -> Value {
        object([
            ("handle", Value::from(self.handle.as_str())),
            ("label", self.label.to_value()),
            ("fields", fields(&self.fields)),
        ])
    }
}

/// One field of a content type, block or field group.
#[derive(Clone, PartialEq, Debug)]
pub struct FieldDef {
    /// The field's handle: its key in the stored document.
    pub handle: String,
    /// The field type with its options.
    pub kind: FieldKind,
    /// The field's name in the form.
    pub label: Label,
    /// The help text the form shows with the field; `None` for none.
    pub help: Option<Label>,
    /// Whether the field must not be empty: an empty required field is a publish-tier problem.
    pub required: bool,
    /// Whether the field is `#[shared]`: not translatable, so its value is the same on every site
    /// of the site group.
    pub shared: bool,
    /// Whether the field is `#[indexed]`: its values are kept in a typed index table, so lists and
    /// queries can sort and filter on it.
    pub indexed: bool,
    /// The implicit title field a content type gets when it declares none.
    pub implicit: bool,
    /// Whether the field follows on a site that follows another: `false` when its declaration, or
    /// the default of its content type, says `follows = false`.
    pub follows: bool,
    /// The tab of a content type's field when the type has tabs.
    pub tab: Option<String>,
    /// The field's layout hint in the form.
    pub width: Width,
    /// In the stored shape of the field type.
    pub default: Value,
}

impl FieldDef {
    /// The canonical JSON form. `follows` is written only for a field that does not follow, as
    /// `"follows": false` directly after `shared`, so a description in which no field opts out is
    /// what it was before the member existed.
    pub(crate) fn to_value(&self) -> Value {
        let mut value = object([
            ("handle", Value::from(self.handle.as_str())),
            ("type", Value::from(self.kind.field_type().wire())),
            ("label", self.label.to_value()),
            ("help", optional_label(self.help.as_ref())),
            ("required", Value::Bool(self.required)),
            ("shared", Value::Bool(self.shared)),
        ]);
        if let Value::Object(members) = &mut value {
            if !self.follows {
                members.insert("follows".to_owned(), Value::Bool(false));
            }
            for (key, member) in [
                ("indexed", Value::Bool(self.indexed)),
                ("implicit", Value::Bool(self.implicit)),
                ("tab", optional_string(self.tab.as_deref())),
                ("width", Value::from(self.width.wire())),
                ("default", self.default.clone()),
                ("options", self.kind.options()),
            ] {
                members.insert(key.to_owned(), member);
            }
        }
        value
    }
}

/// A layout hint of a field.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Width {
    /// The full width of the form; wire form `full`.
    Full,
    /// Half the width of the form; wire form `half`.
    Half,
}

impl Width {
    /// `full` or `half`.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Width::Full => "full",
            Width::Half => "half",
        }
    }

    /// The width of a wire form; `None` for any other text.
    #[must_use]
    pub fn from_wire(wire: &str) -> Option<Width> {
        match wire {
            "full" => Some(Width::Full),
            "half" => Some(Width::Half),
            _ => None,
        }
    }
}

/// The precision of a date/time field.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Precision {
    /// A date and a time, stored in UTC with whole seconds; wire form `date-time`.
    DateTime,
    /// A date without a time, stored as `YYYY-MM-DD`; wire form `date`.
    Date,
}

impl Precision {
    /// `date-time` or `date`.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Precision::DateTime => "date-time",
            Precision::Date => "date",
        }
    }

    /// The precision of a wire form; `None` for any other text.
    #[must_use]
    pub fn from_wire(wire: &str) -> Option<Precision> {
        match wire {
            "date-time" => Some(Precision::DateTime),
            "date" => Some(Precision::Date),
            _ => None,
        }
    }
}

/// The field type of a field, with its options. The wire form is [`FieldType`].
#[derive(Clone, PartialEq, Debug)]
pub enum FieldKind {
    /// A string; field type `text`.
    Text {
        /// Whether the text may hold line breaks; a single-line text refuses them.
        multiline: bool,
        /// Use a fixed-width font for multiline text in the editor.
        monospace: bool,
        /// The most characters (Unicode scalar values) the text may have; `None` for no limit.
        max: Option<u32>,
    },
    /// A rich text document; field type `rich-text`. The profile says which nodes and marks it may
    /// hold.
    RichText(RichTextProfile),
    /// A number; field type `number`.
    Number {
        /// Whether only whole numbers are allowed.
        integer: bool,
        /// The smallest allowed value; `None` for no lower bound.
        min: Option<f64>,
        /// The largest allowed value; `None` for no upper bound.
        max: Option<f64>,
        /// Whether the field may hold `null`.
        nullable: bool,
    },
    /// `true` or `false`; field type `boolean`.
    Boolean,
    /// A date, with or without a time; field type `date-time`.
    DateTime {
        /// Whether the value holds a date and a time or a date only.
        precision: Precision,
    },
    /// An email address; field type `email`.
    Email,
    /// One option of a fixed list; field type `select`.
    Select {
        /// The options, in declaration order.
        options: Vec<OptionDef>,
        /// Whether the field may hold `null`: no option chosen.
        nullable: bool,
    },
    /// Any number of options of a fixed list; field type `multi-select`.
    MultiSelect {
        /// The options, in declaration order.
        options: Vec<OptionDef>,
        /// The fewest options that must be chosen to publish; `None` for no minimum.
        min: Option<u32>,
        /// The most options that may be chosen; `None` for no maximum.
        max: Option<u32>,
    },
    /// One or more references to leaves; field type `relation`.
    Relation {
        /// The handles of the content types the field may point at.
        to: Vec<String>,
        /// Whether the field holds a list of leaves instead of one leaf or `null`.
        multiple: bool,
        /// The fewest leaves the field must hold to publish; `None` for no minimum.
        min: Option<u32>,
        /// The most leaves the field may hold; `None` for no maximum.
        max: Option<u32>,
        /// `#[field(full)]`: in props its targets resolve with all their top-level fields,
        /// blocks and rich text included, instead of the first-level reference form.
        full: bool,
    },
    /// One or more references to assets; field type `asset`.
    Asset {
        /// Empty when every asset type is allowed.
        accept: Vec<AssetKind>,
        /// Whether the field holds a list of assets instead of one asset or `null`.
        multiple: bool,
        /// The fewest assets the field must hold to publish; `None` for no minimum.
        min: Option<u32>,
        /// The most assets the field may hold; `None` for no maximum.
        max: Option<u32>,
    },
    /// A link to a page, a URL, an email address or a phone number; field type `link`.
    Link {
        /// The link types the field allows.
        link_types: Vec<LinkType>,
    },
    /// A video from a provider (YouTube, Vimeo) with its title, poster and metadata; field type
    /// `embed`.
    Embed,
    /// A list of blocks; field type `blocks`.
    Blocks {
        /// The handles of the allowed blocks, in variant order.
        blocks: Vec<String>,
        /// The groups of the block picker, in display order.
        groups: Vec<PickerGroup>,
        /// The fewest blocks the field must hold to publish; `None` for no minimum.
        min: Option<u32>,
        /// The most blocks the field may hold; `None` for no maximum.
        max: Option<u32>,
    },
    /// An embedded field group; field type `struct`.
    Struct {
        /// The handle of the field group.
        group: String,
    },
    /// A list of items of one field group; field type `list`.
    List {
        /// The handle of the items' field group.
        group: String,
        /// The fewest items the field must hold to publish; `None` for no minimum.
        min: Option<u32>,
        /// The most items the field may hold; `None` for no maximum.
        max: Option<u32>,
        /// `#[field(table)]`: the admin edits the items as the rows of a table.
        table: bool,
    },
}

impl FieldKind {
    /// The field type without its options.
    #[must_use]
    pub fn field_type(&self) -> FieldType {
        match self {
            FieldKind::Text { .. } => FieldType::Text,
            FieldKind::RichText(_) => FieldType::RichText,
            FieldKind::Number { .. } => FieldType::Number,
            FieldKind::Boolean => FieldType::Boolean,
            FieldKind::DateTime { .. } => FieldType::DateTime,
            FieldKind::Email => FieldType::Email,
            FieldKind::Select { .. } => FieldType::Select,
            FieldKind::MultiSelect { .. } => FieldType::MultiSelect,
            FieldKind::Relation { .. } => FieldType::Relation,
            FieldKind::Asset { .. } => FieldType::Asset,
            FieldKind::Link { .. } => FieldType::Link,
            FieldKind::Embed => FieldType::Embed,
            FieldKind::Blocks { .. } => FieldType::Blocks,
            FieldKind::Struct { .. } => FieldType::Struct,
            FieldKind::List { .. } => FieldType::List,
        }
    }

    /// The `options` object of the field, its members in canonical order.
    #[must_use]
    pub fn options(&self) -> Value {
        match self {
            FieldKind::Text {
                multiline,
                monospace,
                max,
            } => {
                let mut options =
                    object([("multiline", Value::Bool(*multiline)), ("max", count(*max))]);
                if *monospace {
                    options["monospace"] = Value::Bool(true);
                }
                options
            }
            FieldKind::RichText(profile) => profile.to_value(),
            FieldKind::Number {
                integer,
                min,
                max,
                nullable,
            } => object([
                ("integer", Value::Bool(*integer)),
                ("min", bound(*min, *integer)),
                ("max", bound(*max, *integer)),
                ("nullable", Value::Bool(*nullable)),
            ]),
            FieldKind::Boolean | FieldKind::Email | FieldKind::Embed => Value::Object(Map::new()),
            FieldKind::DateTime { precision } => {
                object([("precision", Value::from(precision.wire()))])
            }
            FieldKind::Select { options, nullable } => object([
                ("options", option_defs(options)),
                ("nullable", Value::Bool(*nullable)),
            ]),
            FieldKind::MultiSelect { options, min, max } => object([
                ("options", option_defs(options)),
                ("min", count(*min)),
                ("max", count(*max)),
            ]),
            FieldKind::Relation {
                to,
                multiple,
                min,
                max,
                full,
            } => {
                let mut options = object([
                    ("to", strings(to)),
                    ("multiple", Value::Bool(*multiple)),
                    ("min", count(*min)),
                    ("max", count(*max)),
                ]);
                if *full {
                    options["full"] = Value::Bool(true);
                }
                options
            }
            FieldKind::Asset {
                accept,
                multiple,
                min,
                max,
            } => object([
                (
                    "accept",
                    Value::Array(accept.iter().map(|kind| Value::from(kind.wire())).collect()),
                ),
                ("multiple", Value::Bool(*multiple)),
                ("min", count(*min)),
                ("max", count(*max)),
            ]),
            FieldKind::Link { link_types } => object([(
                "link_types",
                Value::Array(
                    link_types
                        .iter()
                        .map(|link_type| Value::from(link_type.wire()))
                        .collect(),
                ),
            )]),
            FieldKind::Blocks {
                blocks,
                groups,
                min,
                max,
            } => object([
                ("blocks", strings(blocks)),
                (
                    "groups",
                    Value::Array(groups.iter().map(PickerGroup::to_value).collect()),
                ),
                ("min", count(*min)),
                ("max", count(*max)),
            ]),
            FieldKind::Struct { group } => object([("group", Value::from(group.as_str()))]),
            FieldKind::List {
                group,
                min,
                max,
                table,
            } => {
                let mut options = object([
                    ("group", Value::from(group.as_str())),
                    ("min", count(*min)),
                    ("max", count(*max)),
                ]);
                if *table {
                    options["table"] = Value::Bool(true);
                }
                options
            }
        }
    }
}

/// The fourteen field types, without their options.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FieldType {
    /// A text field; wire form `text`.
    Text,
    /// A rich text field; wire form `rich-text`.
    RichText,
    /// A number field; wire form `number`.
    Number,
    /// A boolean field; wire form `boolean`.
    Boolean,
    /// A date/time field; wire form `date-time`.
    DateTime,
    /// An email field; wire form `email`.
    Email,
    /// A select field; wire form `select`.
    Select,
    /// A multi-select field; wire form `multi-select`.
    MultiSelect,
    /// A relation field; wire form `relation`.
    Relation,
    /// An asset field; wire form `asset`.
    Asset,
    /// A link field; wire form `link`.
    Link,
    /// A video embed field; wire form `embed`.
    Embed,
    /// A blocks field; wire form `blocks`.
    Blocks,
    /// An embedded field group; wire form `struct`.
    Struct,
    /// A list of field group items; wire form `list`.
    List,
}

impl FieldType {
    /// Every field type, in canonical order.
    pub const ALL: [FieldType; 15] = [
        FieldType::Text,
        FieldType::RichText,
        FieldType::Number,
        FieldType::Boolean,
        FieldType::DateTime,
        FieldType::Email,
        FieldType::Select,
        FieldType::MultiSelect,
        FieldType::Relation,
        FieldType::Asset,
        FieldType::Link,
        FieldType::Embed,
        FieldType::Blocks,
        FieldType::Struct,
        FieldType::List,
    ];

    /// The wire form: `text`, `rich-text`, `number`, `boolean`, `date-time`, `email`, `select`,
    /// `multi-select`, `relation`, `asset`, `link`, `embed`, `blocks`, `struct` or `list`.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            FieldType::Text => "text",
            FieldType::RichText => "rich-text",
            FieldType::Number => "number",
            FieldType::Boolean => "boolean",
            FieldType::DateTime => "date-time",
            FieldType::Email => "email",
            FieldType::Select => "select",
            FieldType::MultiSelect => "multi-select",
            FieldType::Relation => "relation",
            FieldType::Asset => "asset",
            FieldType::Link => "link",
            FieldType::Embed => "embed",
            FieldType::Blocks => "blocks",
            FieldType::Struct => "struct",
            FieldType::List => "list",
        }
    }

    /// The field type of a wire form; `None` for any other text.
    #[must_use]
    pub fn from_wire(wire: &str) -> Option<FieldType> {
        FieldType::ALL
            .into_iter()
            .find(|field_type| field_type.wire() == wire)
    }
}

/// One option of a select or multi-select field.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OptionDef {
    /// A type handle.
    pub value: String,
    /// The option's name in the form.
    pub label: Label,
}

impl OptionDef {
    fn to_value(&self) -> Value {
        object([
            ("value", Value::from(self.value.as_str())),
            ("label", self.label.to_value()),
        ])
    }
}

/// A group of the block picker of a blocks field.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PickerGroup {
    /// The group's handle.
    pub handle: String,
    /// The group's name in the block picker.
    pub label: Label,
    /// The blocks of the group, in variant order.
    pub blocks: Vec<String>,
}

impl PickerGroup {
    fn to_value(&self) -> Value {
        object([
            ("handle", Value::from(self.handle.as_str())),
            ("label", self.label.to_value()),
            ("blocks", strings(&self.blocks)),
        ])
    }
}

/// A link type shared by link fields and rich text marks.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LinkType {
    /// A link to a leaf; wire form `page`.
    Page,
    /// A web URL or same-page anchor, wire form `url`.
    Url,
    /// A link to an email address; wire form `email`.
    Email,
    /// A link to a phone number; wire form `phone`.
    Phone,
    /// A link to the original file of an asset; wire form `asset`.
    Asset,
}

impl LinkType {
    /// The link types in their canonical order.
    pub const ALL: [LinkType; 5] = [
        LinkType::Page,
        LinkType::Url,
        LinkType::Email,
        LinkType::Phone,
        LinkType::Asset,
    ];

    /// The wire form of the link type.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            LinkType::Page => "page",
            LinkType::Url => "url",
            LinkType::Email => "email",
            LinkType::Phone => "phone",
            LinkType::Asset => "asset",
        }
    }

    /// The link type of a wire form; `None` for any other text.
    #[must_use]
    pub fn from_wire(wire: &str) -> Option<LinkType> {
        LinkType::ALL
            .into_iter()
            .find(|link_type| link_type.wire() == wire)
    }
}

/// An asset type; wire form `image`, `document`, `video`, `other`.
#[derive(
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Debug,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum AssetKind {
    /// An image, such as JPEG, PNG or SVG; wire form `image`.
    Image,
    /// A document, such as PDF; wire form `document`.
    Document,
    /// A video, such as MP4 or WebM; wire form `video`.
    Video,
    /// Any other file, such as MP3 or ZIP; wire form `other`.
    Other,
}

impl AssetKind {
    /// The four asset types, in their canonical order.
    pub const ALL: [AssetKind; 4] = [
        AssetKind::Image,
        AssetKind::Document,
        AssetKind::Video,
        AssetKind::Other,
    ];

    /// The wire form: `image`, `document`, `video` or `other`.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            AssetKind::Image => "image",
            AssetKind::Document => "document",
            AssetKind::Video => "video",
            AssetKind::Other => "other",
        }
    }

    /// The asset type of a wire form; `None` for any other text.
    #[must_use]
    pub fn from_wire(wire: &str) -> Option<AssetKind> {
        AssetKind::ALL.into_iter().find(|kind| kind.wire() == wire)
    }
}

/// Where a leaf of a content type previews.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PreviewTarget {
    /// A routable type: the leaf previews at its own URL.
    Own,
    /// A non-routable type with `preview = "<path>"`: that path on the current site.
    Path(String),
    /// A non-routable type without a preview.
    None,
}

impl PreviewTarget {
    fn to_value(&self) -> Value {
        let (target, path) = match self {
            PreviewTarget::Own => ("own", Value::Null),
            PreviewTarget::Path(path) => ("path", Value::from(path.as_str())),
            PreviewTarget::None => ("none", Value::Null),
        };
        object([("target", Value::from(target)), ("path", path)])
    }
}

/// A panel kind; wire form `list`, `tree`, `single`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PanelKind {
    /// The direct children of a parent that have one content type, as a table; wire form `list`.
    List,
    /// The subtree of one leaf; wire form `tree`.
    Tree,
    /// One leaf; wire form `single`.
    Single,
}

impl PanelKind {
    /// The three panel kinds, in their canonical order.
    pub const ALL: [PanelKind; 3] = [PanelKind::List, PanelKind::Tree, PanelKind::Single];

    /// The wire form: `list`, `tree` or `single`.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            PanelKind::List => "list",
            PanelKind::Tree => "tree",
            PanelKind::Single => "single",
        }
    }

    /// The panel kind of a wire form; `None` for any other text.
    #[must_use]
    pub fn from_wire(wire: &str) -> Option<PanelKind> {
        PanelKind::ALL.into_iter().find(|kind| kind.wire() == wire)
    }
}

/// A panel as the description holds it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PanelDef {
    /// The panel's handle, unique within its site group.
    pub handle: String,
    /// The panel's kind.
    pub kind: PanelKind,
    /// The panel's name in the admin sidebar.
    pub label: Label,
    /// The path literal of a list panel's parent (a leaf's path, or `/_data`) or of a tree panel's
    /// root; `None` for a single panel.
    pub from: Option<String>,
    /// The handle of the one content type a list panel lists; `None` for the other kinds.
    pub content_type: Option<String>,
    /// A list panel's default sort key: `title` or the handle of an indexed field, with `-` in
    /// front for descending; `title` unless the panel declares another. `None` for the other kinds.
    pub sort: Option<String>,
    /// A list panel's columns in order: `title`, `status` or the handle of a top-level field;
    /// `["title", "status"]` unless the panel declares others. Empty for the other kinds.
    pub columns: Vec<String>,
    /// The path literals of the leaves under a tree panel's root whose descendants the tree does
    /// not show; empty for the other kinds.
    pub exclude: Vec<String>,
    /// The path literal of the one leaf a single panel opens; `None` for the other kinds.
    pub leaf: Option<String>,
}

impl PanelDef {
    /// The panel's JSON form in the description: `PanelJson`, which `schema_describe` also lists
    /// per site group.
    pub(crate) fn to_value(&self) -> Value {
        object([
            ("handle", Value::from(self.handle.as_str())),
            ("kind", Value::from(self.kind.wire())),
            ("label", self.label.to_value()),
            ("from", optional_string(self.from.as_deref())),
            (
                "content_type",
                optional_string(self.content_type.as_deref()),
            ),
            ("sort", optional_string(self.sort.as_deref())),
            ("columns", strings(&self.columns)),
            ("exclude", strings(&self.exclude)),
            ("leaf", optional_string(self.leaf.as_deref())),
        ])
    }
}

/// The panels under one sidebar heading.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PanelSection {
    /// The sidebar heading.
    pub heading: Label,
    /// The panels under the heading, in declaration order.
    pub panels: Vec<PanelDef>,
}

impl PanelSection {
    fn to_value(&self) -> Value {
        object([
            ("heading", self.heading.to_value()),
            (
                "panels",
                Value::Array(self.panels.iter().map(PanelDef::to_value).collect()),
            ),
        ])
    }
}

/// A JSON object with its members in the given order.
pub(crate) fn object<const N: usize>(members: [(&str, Value); N]) -> Value {
    Value::Object(
        members
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect::<Map<String, Value>>(),
    )
}

fn strings(values: &[String]) -> Value {
    Value::Array(
        values
            .iter()
            .map(|value| Value::from(value.as_str()))
            .collect(),
    )
}

fn optional_string(value: Option<&str>) -> Value {
    value.map_or(Value::Null, Value::from)
}

fn optional_label(label: Option<&Label>) -> Value {
    label.map_or(Value::Null, Label::to_value)
}

fn count(value: Option<u32>) -> Value {
    value.map_or(Value::Null, Value::from)
}

/// A bound of a number field: written as an integer on an integer field, also in the arguments of a
/// number's problem.
pub(crate) fn bound(value: Option<f64>, integer: bool) -> Value {
    match value {
        None => Value::Null,
        // A whole number within the safe integer range converts without loss.
        Some(value) if integer && value.fract() == 0.0 && value.abs() <= MAX_SAFE_INTEGER => {
            Value::from(value as i64)
        }
        Some(value) => Value::from(value),
    }
}

/// The largest integer an integer field stores: 2^53 - 1, exactly representable as an f64.
pub(crate) const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991_i64 as f64;

fn option_defs(options: &[OptionDef]) -> Value {
    Value::Array(options.iter().map(OptionDef::to_value).collect())
}

fn fields(fields: &[FieldDef]) -> Value {
    Value::Array(fields.iter().map(FieldDef::to_value).collect())
}
