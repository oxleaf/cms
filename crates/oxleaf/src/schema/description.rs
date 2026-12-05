//! The schema description: its definition types (docs/spec/content-model.md 4.2), content type
//! properties (3), panels in the description (8.3) and the canonical JSON form (4.4).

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

    #[must_use]
    pub fn content_type(&self, handle: &str) -> Option<&ContentTypeDef> {
        self.content_types.iter().find(|def| def.handle == handle)
    }

    /// The blocks, sorted by handle.
    #[must_use]
    pub fn blocks(&self) -> &[BlockDef] {
        &self.blocks
    }

    #[must_use]
    pub fn block(&self, handle: &str) -> Option<&BlockDef> {
        self.blocks.iter().find(|def| def.handle == handle)
    }

    /// The field groups, sorted by handle.
    #[must_use]
    pub fn groups(&self) -> &[GroupDef] {
        &self.groups
    }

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

    /// The canonical JSON form (4.4): two-space indentation, `\n` line ends, one `\n` after the
    /// closing brace, every member always present. Building the description twice from the same
    /// code yields the same bytes.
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

    /// Whether a leaf of content type `child` may be created or moved under `parent` (3.2):
    /// false for a content type the description does not know; under the tree root exactly the
    /// routable types; under `/_data` exactly the non-routable ones; under a leaf the types its
    /// content type lists in `children`.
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
    pub handle: String,
    pub label: Label,
    pub label_plural: Label,
    pub icon: Option<String>,
    pub routable: bool,
    /// The allowed child types, in declaration order.
    pub children: Vec<String>,
    /// The handle of the title field (3.3).
    pub title: String,
    /// The page a routable type renders with; `None` for a non-routable type (3.4).
    pub page: Option<String>,
    pub preview: PreviewTarget,
    pub tabs: Vec<TabDef>,
    pub fields: Vec<FieldDef>,
}

impl ContentTypeDef {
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

/// A tab of a content type's form (3.6).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TabDef {
    pub handle: String,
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
    pub handle: String,
    pub label: Label,
    pub label_plural: Label,
    /// The picker's one-line description.
    pub help: Option<Label>,
    pub icon: Option<String>,
    pub fields: Vec<FieldDef>,
}

impl BlockDef {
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
    pub handle: String,
    pub label: Label,
    pub fields: Vec<FieldDef>,
}

impl GroupDef {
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
    pub handle: String,
    pub kind: FieldKind,
    pub label: Label,
    pub help: Option<Label>,
    pub required: bool,
    pub shared: bool,
    pub indexed: bool,
    /// The implicit title field of 3.3.
    pub implicit: bool,
    /// The tab of a content type's field when the type has tabs.
    pub tab: Option<String>,
    pub width: Width,
    /// In the stored shape of the field type (section 6).
    pub default: Value,
}

impl FieldDef {
    pub(crate) fn to_value(&self) -> Value {
        object([
            ("handle", Value::from(self.handle.as_str())),
            ("type", Value::from(self.kind.field_type().wire())),
            ("label", self.label.to_value()),
            ("help", optional_label(self.help.as_ref())),
            ("required", Value::Bool(self.required)),
            ("shared", Value::Bool(self.shared)),
            ("indexed", Value::Bool(self.indexed)),
            ("implicit", Value::Bool(self.implicit)),
            ("tab", optional_string(self.tab.as_deref())),
            ("width", Value::from(self.width.wire())),
            ("default", self.default.clone()),
            ("options", self.kind.options()),
        ])
    }
}

/// A layout hint of a field.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Width {
    Full,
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
    DateTime,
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

    #[must_use]
    pub fn from_wire(wire: &str) -> Option<Precision> {
        match wire {
            "date-time" => Some(Precision::DateTime),
            "date" => Some(Precision::Date),
            _ => None,
        }
    }
}

/// The field type of a field, with its options. The wire form is the field type enumeration of
/// docs/spec/architecture.md 5.11; the beta has exactly these fourteen.
#[derive(Clone, PartialEq, Debug)]
pub enum FieldKind {
    Text {
        multiline: bool,
        max: Option<u32>,
    },
    RichText(RichTextProfile),
    Number {
        integer: bool,
        min: Option<f64>,
        max: Option<f64>,
        nullable: bool,
    },
    Boolean,
    DateTime {
        precision: Precision,
    },
    Email,
    Select {
        options: Vec<OptionDef>,
        nullable: bool,
    },
    MultiSelect {
        options: Vec<OptionDef>,
        min: Option<u32>,
        max: Option<u32>,
    },
    Relation {
        to: Vec<String>,
        multiple: bool,
        min: Option<u32>,
        max: Option<u32>,
    },
    Asset {
        /// Empty when every asset type is allowed.
        accept: Vec<AssetKind>,
        multiple: bool,
        min: Option<u32>,
        max: Option<u32>,
    },
    Link {
        link_types: Vec<LinkType>,
    },
    Blocks {
        blocks: Vec<String>,
        groups: Vec<PickerGroup>,
        min: Option<u32>,
        max: Option<u32>,
    },
    Struct {
        group: String,
    },
    List {
        group: String,
        min: Option<u32>,
        max: Option<u32>,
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
            FieldKind::Blocks { .. } => FieldType::Blocks,
            FieldKind::Struct { .. } => FieldType::Struct,
            FieldKind::List { .. } => FieldType::List,
        }
    }

    /// The `options` object of the field, members in the order of the table of 4.4.
    #[must_use]
    pub fn options(&self) -> Value {
        match self {
            FieldKind::Text { multiline, max } => {
                object([("multiline", Value::Bool(*multiline)), ("max", count(*max))])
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
            FieldKind::Boolean | FieldKind::Email => Value::Object(Map::new()),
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
            } => object([
                ("to", strings(to)),
                ("multiple", Value::Bool(*multiple)),
                ("min", count(*min)),
                ("max", count(*max)),
            ]),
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
            FieldKind::List { group, min, max } => object([
                ("group", Value::from(group.as_str())),
                ("min", count(*min)),
                ("max", count(*max)),
            ]),
        }
    }
}

/// The fourteen field types, without their options.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FieldType {
    Text,
    RichText,
    Number,
    Boolean,
    DateTime,
    Email,
    Select,
    MultiSelect,
    Relation,
    Asset,
    Link,
    Blocks,
    Struct,
    List,
}

impl FieldType {
    /// Every field type, in the order of docs/spec/architecture.md 5.11.
    pub const ALL: [FieldType; 14] = [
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
        FieldType::Blocks,
        FieldType::Struct,
        FieldType::List,
    ];

    /// The wire form: `text`, `rich-text`, `number`, `boolean`, `date-time`, `email`, `select`,
    /// `multi-select`, `relation`, `asset`, `link`, `blocks`, `struct` or `list`.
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
            FieldType::Blocks => "blocks",
            FieldType::Struct => "struct",
            FieldType::List => "list",
        }
    }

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
    pub handle: String,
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

/// A link type; wire form `page`, `url`, `email`, `phone`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LinkType {
    Page,
    Url,
    Email,
    Phone,
}

impl LinkType {
    /// The four link types, in their canonical order.
    pub const ALL: [LinkType; 4] = [
        LinkType::Page,
        LinkType::Url,
        LinkType::Email,
        LinkType::Phone,
    ];

    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            LinkType::Page => "page",
            LinkType::Url => "url",
            LinkType::Email => "email",
            LinkType::Phone => "phone",
        }
    }

    #[must_use]
    pub fn from_wire(wire: &str) -> Option<LinkType> {
        LinkType::ALL
            .into_iter()
            .find(|link_type| link_type.wire() == wire)
    }
}

/// An asset type; wire form `image`, `document`, `video`, `other`. docs/spec/assets.md decides an
/// asset's type.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AssetKind {
    Image,
    Document,
    Video,
    Other,
}

impl AssetKind {
    pub const ALL: [AssetKind; 4] = [
        AssetKind::Image,
        AssetKind::Document,
        AssetKind::Video,
        AssetKind::Other,
    ];

    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            AssetKind::Image => "image",
            AssetKind::Document => "document",
            AssetKind::Video => "video",
            AssetKind::Other => "other",
        }
    }

    #[must_use]
    pub fn from_wire(wire: &str) -> Option<AssetKind> {
        AssetKind::ALL.into_iter().find(|kind| kind.wire() == wire)
    }
}

/// Where a leaf of a content type previews (3.5).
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
    List,
    Tree,
    Single,
}

impl PanelKind {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            PanelKind::List => "list",
            PanelKind::Tree => "tree",
            PanelKind::Single => "single",
        }
    }

    #[must_use]
    pub fn from_wire(wire: &str) -> Option<PanelKind> {
        [PanelKind::List, PanelKind::Tree, PanelKind::Single]
            .into_iter()
            .find(|kind| kind.wire() == wire)
    }
}

/// A panel as the description holds it (8.3).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PanelDef {
    pub handle: String,
    pub kind: PanelKind,
    pub label: Label,
    pub from: Option<String>,
    pub content_type: Option<String>,
    pub sort: Option<String>,
    pub columns: Vec<String>,
    pub exclude: Vec<String>,
    pub leaf: Option<String>,
}

impl PanelDef {
    /// The panel's JSON form in the description (8.3): `PanelJson`, which `schema_describe` also
    /// lists per site group (docs/spec/actions.md 8.4).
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
    pub heading: Label,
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

/// A bound of a number field: written as an integer on an integer field (4.4), also in the
/// arguments of a number's problem.
pub(crate) fn bound(value: Option<f64>, integer: bool) -> Value {
    match value {
        None => Value::Null,
        // A whole number within the integer range of 6.4 converts without loss.
        Some(value) if integer && value.fract() == 0.0 && value.abs() <= MAX_SAFE_INTEGER => {
            Value::from(value as i64)
        }
        Some(value) => Value::from(value),
    }
}

/// The largest integer an integer field stores (6.4): 2^53 - 1, exactly representable as an f64.
pub(crate) const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991_i64 as f64;

fn option_defs(options: &[OptionDef]) -> Value {
    Value::Array(options.iter().map(OptionDef::to_value).collect())
}

fn fields(fields: &[FieldDef]) -> Value {
    Value::Array(fields.iter().map(FieldDef::to_value).collect())
}
