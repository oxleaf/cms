//! Reading the canonical JSON form back into a description (`from_json`). The reader is strict:
//! every member must be present with the right JSON type, and no other member may appear.

use serde_json::{Map, Value};

use super::SchemaError;
use super::description::{
    AssetKind, BlockDef, ContentTypeDef, FieldDef, FieldKind, FieldType, GroupDef, LinkType,
    OptionDef, PanelDef, PanelKind, PanelSection, PickerGroup, Precision, PreviewTarget,
    SCHEMA_VERSION, SchemaDescription, SiteGroupPanels, TabDef, Width,
};
use super::label::Label;
use super::rich_text::{RichTextCatalog, RichTextProfile};

type Result<T> = std::result::Result<T, String>;

/// Reads a description from its canonical JSON form.
pub(crate) fn from_json(json: &str) -> std::result::Result<SchemaDescription, SchemaError> {
    let value: Value = serde_json::from_str(json)
        .map_err(|error| SchemaError::InvalidJson(format!("not JSON: {error}")))?;
    from_value(&value)
}

/// Reads a description from its canonical form as a JSON value, such as the `schema` member of a
/// schema snapshot.
pub(crate) fn from_value(value: &Value) -> std::result::Result<SchemaDescription, SchemaError> {
    description(value).map_err(SchemaError::InvalidJson)
}

fn description(value: &Value) -> Result<SchemaDescription> {
    let mut root = Object::new(
        value,
        "the description",
        &[
            "oxleaf_schema",
            "content_types",
            "blocks",
            "groups",
            "panels",
            "rich_text",
        ],
    )?;
    let version = root.take("oxleaf_schema")?;
    if version.as_u64() != Some(SCHEMA_VERSION) {
        return Err(format!("`oxleaf_schema` must be {SCHEMA_VERSION}"));
    }
    let content_types = array(root.take("content_types")?, "content_types", content_type)?;
    let blocks = array(root.take("blocks")?, "blocks", block)?;
    let groups = array(root.take("groups")?, "groups", group)?;
    let panels = array(root.take("panels")?, "panels", site_group_panels)?;
    let rich_text = rich_text_catalog(root.take("rich_text")?)?;
    if rich_text != RichTextCatalog::default() {
        return Err("`rich_text` is not the catalogue of this version".to_owned());
    }
    Ok(SchemaDescription::from_parts(
        content_types,
        blocks,
        groups,
        panels,
    ))
}

fn content_type(value: &Value, at: &str) -> Result<ContentTypeDef> {
    let mut object = Object::new(
        value,
        at,
        &[
            "handle",
            "label",
            "label_plural",
            "icon",
            "routable",
            "children",
            "title",
            "page",
            "preview",
            "tabs",
            "fields",
        ],
    )?;
    Ok(ContentTypeDef {
        handle: object.string("handle")?,
        label: object.label("label")?,
        label_plural: object.label("label_plural")?,
        icon: object.optional_string("icon")?,
        routable: object.bool("routable")?,
        children: object.strings("children")?,
        title: object.string("title")?,
        page: object.optional_string("page")?,
        preview: preview(object.take("preview")?, &format!("{at}.preview"))?,
        tabs: array(object.take("tabs")?, &format!("{at}.tabs"), tab)?,
        fields: array(object.take("fields")?, &format!("{at}.fields"), field)?,
    })
}

fn preview(value: &Value, at: &str) -> Result<PreviewTarget> {
    let mut object = Object::new(value, at, &["target", "path"])?;
    let target = object.string("target")?;
    let path = object.optional_string("path")?;
    match (target.as_str(), path) {
        ("own", None) => Ok(PreviewTarget::Own),
        ("none", None) => Ok(PreviewTarget::None),
        ("path", Some(path)) => Ok(PreviewTarget::Path(path)),
        _ => Err(format!("{at} is not a preview target")),
    }
}

fn tab(value: &Value, at: &str) -> Result<TabDef> {
    let mut object = Object::new(value, at, &["handle", "label"])?;
    Ok(TabDef {
        handle: object.string("handle")?,
        label: object.label("label")?,
    })
}

fn block(value: &Value, at: &str) -> Result<BlockDef> {
    let mut object = Object::new(
        value,
        at,
        &["handle", "label", "label_plural", "help", "icon", "fields"],
    )?;
    Ok(BlockDef {
        handle: object.string("handle")?,
        label: object.label("label")?,
        label_plural: object.label("label_plural")?,
        help: object.optional_label("help")?,
        icon: object.optional_string("icon")?,
        fields: array(object.take("fields")?, &format!("{at}.fields"), field)?,
    })
}

fn group(value: &Value, at: &str) -> Result<GroupDef> {
    let mut object = Object::new(value, at, &["handle", "label", "fields"])?;
    Ok(GroupDef {
        handle: object.string("handle")?,
        label: object.label("label")?,
        fields: array(object.take("fields")?, &format!("{at}.fields"), field)?,
    })
}

fn field(value: &Value, at: &str) -> Result<FieldDef> {
    // `follows` is the one optional member: a field object without it follows.
    let follows = match value.get("follows") {
        None => true,
        Some(Value::Bool(false)) => false,
        Some(_) => return Err(format!("{at}.follows must be false when it is present")),
    };
    let stripped;
    let value = match value.as_object() {
        Some(members) if members.contains_key("follows") => {
            let mut members = members.clone();
            members.remove("follows");
            stripped = Value::Object(members);
            &stripped
        }
        _ => value,
    };
    let mut object = Object::new(
        value,
        at,
        &[
            "handle", "type", "label", "help", "required", "shared", "indexed", "implicit", "tab",
            "width", "default", "options",
        ],
    )?;
    let handle = object.string("handle")?;
    let at = format!("{at} (`{handle}`)");
    let field_type = object.string("type")?;
    let field_type = FieldType::from_wire(&field_type)
        .ok_or_else(|| format!("{at}: `{field_type}` is not a field type"))?;
    let label = object.label("label")?;
    let help = object.optional_label("help")?;
    let required = object.bool("required")?;
    let shared = object.bool("shared")?;
    let indexed = object.bool("indexed")?;
    let implicit = object.bool("implicit")?;
    let tab = object.optional_string("tab")?;
    let width = object.string("width")?;
    let width =
        Width::from_wire(&width).ok_or_else(|| format!("{at}: `{width}` is not a width"))?;
    let default = object.take("default")?.clone();
    let kind = kind(
        field_type,
        object.take("options")?,
        &format!("{at}.options"),
    )?;
    Ok(FieldDef {
        handle,
        kind,
        label,
        help,
        required,
        shared,
        indexed,
        implicit,
        follows,
        tab,
        width,
        default,
    })
}

fn kind(field_type: FieldType, value: &Value, at: &str) -> Result<FieldKind> {
    Ok(match field_type {
        FieldType::Text => {
            let monospace = value.get("monospace").is_some();
            let members: &[&str] = if monospace {
                &["multiline", "max", "monospace"]
            } else {
                &["multiline", "max"]
            };
            let mut object = Object::new(value, at, members)?;
            let multiline = object.bool("multiline")?;
            if monospace && (!multiline || !object.bool("monospace")?) {
                return Err(format!(
                    "{at}.monospace must be true on a multiline text field"
                ));
            }
            FieldKind::Text {
                multiline,
                monospace,
                max: object.count("max")?,
            }
        }
        FieldType::RichText => {
            let mut object = Object::new(
                value,
                at,
                &["nodes", "marks", "heading_levels", "link_types"],
            )?;
            let profile = RichTextProfile {
                nodes: object.strings("nodes")?,
                marks: object.strings("marks")?,
                heading_levels: array(
                    object.take("heading_levels")?,
                    &format!("{at}.heading_levels"),
                    |value, at| {
                        value
                            .as_u64()
                            .and_then(|level| u8::try_from(level).ok())
                            .filter(|level| (1..=6).contains(level))
                            .ok_or_else(|| format!("{at} is not a heading level"))
                    },
                )?,
                link_types: link_types(object.take("link_types")?, &format!("{at}.link_types"))?,
            };
            FieldKind::RichText(profile)
        }
        FieldType::Number => {
            let mut object = Object::new(value, at, &["integer", "min", "max", "nullable"])?;
            FieldKind::Number {
                integer: object.bool("integer")?,
                min: object.number("min")?,
                max: object.number("max")?,
                nullable: object.bool("nullable")?,
            }
        }
        FieldType::Boolean => {
            Object::new(value, at, &[])?;
            FieldKind::Boolean
        }
        FieldType::DateTime => {
            let mut object = Object::new(value, at, &["precision"])?;
            let precision = object.string("precision")?;
            FieldKind::DateTime {
                precision: Precision::from_wire(&precision)
                    .ok_or_else(|| format!("{at}: `{precision}` is not a precision"))?,
            }
        }
        FieldType::Email => {
            Object::new(value, at, &[])?;
            FieldKind::Email
        }
        FieldType::Embed => {
            Object::new(value, at, &[])?;
            FieldKind::Embed
        }
        FieldType::Select => {
            let mut object = Object::new(value, at, &["options", "nullable"])?;
            FieldKind::Select {
                options: array(object.take("options")?, &format!("{at}.options"), option)?,
                nullable: object.bool("nullable")?,
            }
        }
        FieldType::MultiSelect => {
            let mut object = Object::new(value, at, &["options", "min", "max"])?;
            FieldKind::MultiSelect {
                options: array(object.take("options")?, &format!("{at}.options"), option)?,
                min: object.count("min")?,
                max: object.count("max")?,
            }
        }
        FieldType::Relation => {
            let full = value.get("full").is_some();
            let members: &[&str] = if full {
                &["to", "multiple", "min", "max", "full"]
            } else {
                &["to", "multiple", "min", "max"]
            };
            let mut object = Object::new(value, at, members)?;
            if full && !object.bool("full")? {
                return Err(format!("{at}.full must be true when present"));
            }
            FieldKind::Relation {
                to: object.strings("to")?,
                multiple: object.bool("multiple")?,
                min: object.count("min")?,
                max: object.count("max")?,
                full,
            }
        }
        FieldType::Asset => {
            let mut object = Object::new(value, at, &["accept", "multiple", "min", "max"])?;
            FieldKind::Asset {
                accept: array(
                    object.take("accept")?,
                    &format!("{at}.accept"),
                    |value, at| {
                        value
                            .as_str()
                            .and_then(AssetKind::from_wire)
                            .ok_or_else(|| format!("{at} is not an asset type"))
                    },
                )?,
                multiple: object.bool("multiple")?,
                min: object.count("min")?,
                max: object.count("max")?,
            }
        }
        FieldType::Link => {
            let mut object = Object::new(value, at, &["link_types"])?;
            FieldKind::Link {
                link_types: link_types(object.take("link_types")?, &format!("{at}.link_types"))?,
            }
        }
        FieldType::Blocks => {
            let mut object = Object::new(value, at, &["blocks", "groups", "min", "max"])?;
            FieldKind::Blocks {
                blocks: object.strings("blocks")?,
                groups: array(
                    object.take("groups")?,
                    &format!("{at}.groups"),
                    picker_group,
                )?,
                min: object.count("min")?,
                max: object.count("max")?,
            }
        }
        FieldType::Struct => {
            let mut object = Object::new(value, at, &["group"])?;
            FieldKind::Struct {
                group: object.string("group")?,
            }
        }
        FieldType::List => {
            let table = value.get("table").is_some();
            let members: &[&str] = if table {
                &["group", "min", "max", "table"]
            } else {
                &["group", "min", "max"]
            };
            let mut object = Object::new(value, at, members)?;
            if table && !object.bool("table")? {
                return Err(format!("{at}.table must be true when present"));
            }
            FieldKind::List {
                group: object.string("group")?,
                min: object.count("min")?,
                max: object.count("max")?,
                table,
            }
        }
    })
}

fn link_types(value: &Value, at: &str) -> Result<Vec<LinkType>> {
    array(value, at, |value, at| {
        value
            .as_str()
            .and_then(LinkType::from_wire)
            .ok_or_else(|| format!("{at} is not a link type"))
    })
}

fn option(value: &Value, at: &str) -> Result<OptionDef> {
    let mut object = Object::new(value, at, &["value", "label"])?;
    Ok(OptionDef {
        value: object.string("value")?,
        label: object.label("label")?,
    })
}

fn picker_group(value: &Value, at: &str) -> Result<PickerGroup> {
    let mut object = Object::new(value, at, &["handle", "label", "blocks"])?;
    Ok(PickerGroup {
        handle: object.string("handle")?,
        label: object.label("label")?,
        blocks: object.strings("blocks")?,
    })
}

fn site_group_panels(value: &Value, at: &str) -> Result<SiteGroupPanels> {
    let mut object = Object::new(value, at, &["site_group", "sections"])?;
    let site_group = object.string("site_group")?;
    let sections = array(object.take("sections")?, &format!("{at}.sections"), section)?;
    Ok(SiteGroupPanels::new(site_group, sections))
}

fn section(value: &Value, at: &str) -> Result<PanelSection> {
    let mut object = Object::new(value, at, &["heading", "panels"])?;
    Ok(PanelSection {
        heading: object.label("heading")?,
        panels: array(object.take("panels")?, &format!("{at}.panels"), panel)?,
    })
}

fn panel(value: &Value, at: &str) -> Result<PanelDef> {
    let mut object = Object::new(
        value,
        at,
        &[
            "handle",
            "kind",
            "label",
            "from",
            "content_type",
            "sort",
            "columns",
            "exclude",
            "leaf",
        ],
    )?;
    let handle = object.string("handle")?;
    let kind = object.string("kind")?;
    Ok(PanelDef {
        handle,
        kind: PanelKind::from_wire(&kind)
            .ok_or_else(|| format!("{at}: `{kind}` is not a panel kind"))?,
        label: object.label("label")?,
        from: object.optional_string("from")?,
        content_type: object.optional_string("content_type")?,
        sort: object.optional_string("sort")?,
        columns: object.strings("columns")?,
        exclude: object.strings("exclude")?,
        leaf: object.optional_string("leaf")?,
    })
}

fn rich_text_catalog(value: &Value) -> Result<RichTextCatalog> {
    let mut object = Object::new(value, "rich_text", &["mark_order", "url_schemes"])?;
    Ok(RichTextCatalog {
        mark_order: object.strings("mark_order")?,
        url_schemes: object.strings("url_schemes")?,
    })
}

/// The elements of a JSON array, each read with `read`.
fn array<T>(value: &Value, at: &str, read: impl Fn(&Value, &str) -> Result<T>) -> Result<Vec<T>> {
    let Some(elements) = value.as_array() else {
        return Err(format!("{at} must be an array"));
    };
    elements
        .iter()
        .enumerate()
        .map(|(index, element)| read(element, &format!("{at}[{index}]")))
        .collect()
}

/// A JSON object whose members must be exactly the expected ones.
struct Object<'a> {
    map: &'a Map<String, Value>,
    at: String,
}

impl<'a> Object<'a> {
    fn new(value: &'a Value, at: &str, members: &[&str]) -> Result<Object<'a>> {
        let Some(map) = value.as_object() else {
            return Err(format!("{at} must be an object"));
        };
        if let Some(unknown) = map.keys().find(|key| !members.contains(&key.as_str())) {
            return Err(format!("{at} has the unknown member `{unknown}`"));
        }
        if let Some(missing) = members.iter().find(|member| !map.contains_key(**member)) {
            return Err(format!("{at} lacks the member `{missing}`"));
        }
        Ok(Object {
            map,
            at: at.to_owned(),
        })
    }

    fn take(&mut self, member: &str) -> Result<&'a Value> {
        self.map
            .get(member)
            .ok_or_else(|| format!("{} lacks the member `{member}`", self.at))
    }

    fn wrong(&self, member: &str, what: &str) -> String {
        format!("{}.{member} must be {what}", self.at)
    }

    fn string(&mut self, member: &str) -> Result<String> {
        self.take(member)?
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| self.wrong(member, "a string"))
    }

    fn optional_string(&mut self, member: &str) -> Result<Option<String>> {
        match self.take(member)? {
            Value::Null => Ok(None),
            Value::String(text) => Ok(Some(text.clone())),
            _ => Err(self.wrong(member, "a string or null")),
        }
    }

    fn bool(&mut self, member: &str) -> Result<bool> {
        self.take(member)?
            .as_bool()
            .ok_or_else(|| self.wrong(member, "a boolean"))
    }

    fn strings(&mut self, member: &str) -> Result<Vec<String>> {
        let at = format!("{}.{member}", self.at);
        array(self.take(member)?, &at, |value, at| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{at} must be a string"))
        })
    }

    fn label(&mut self, member: &str) -> Result<Label> {
        let at = format!("{}.{member}", self.at);
        Label::from_value(self.take(member)?).map_err(|problem| format!("{at}: {problem}"))
    }

    fn optional_label(&mut self, member: &str) -> Result<Option<Label>> {
        match self.take(member)? {
            Value::Null => Ok(None),
            _ => self.label(member).map(Some),
        }
    }

    fn count(&mut self, member: &str) -> Result<Option<u32>> {
        match self.take(member)? {
            Value::Null => Ok(None),
            value => value
                .as_u64()
                .and_then(|count| u32::try_from(count).ok())
                .map(Some)
                .ok_or_else(|| self.wrong(member, "a count or null")),
        }
    }

    fn number(&mut self, member: &str) -> Result<Option<f64>> {
        match self.take(member)? {
            Value::Null => Ok(None),
            value => value
                .as_f64()
                .map(Some)
                .ok_or_else(|| self.wrong(member, "a number or null")),
        }
    }
}
