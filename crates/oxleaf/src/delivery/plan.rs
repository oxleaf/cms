//! The props plan of a content type and the one pure mapping from stored fields to props values.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use uuid::Uuid;

use super::props::{
    AssetRef, BlockProps, EmbedProps, ItemProps, LeafRef, LinkValue, LinkedLeaf, PropMap, PropValue,
};
use super::richtext;
use super::url::{UrlPolicy, sanitize_url};
use crate::id::{AssetId, LeafId};
use crate::schema::document::references::valid_suffix;
use crate::schema::{ContentTypeDef, FieldDef, FieldKind, FieldType, SchemaDescription};

/// The part of the schema description the mapping of fields to props values needs, for one
/// content type. Both mapping functions, this crate's and the browser's, read only this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PropsPlan {
    /// The content type handle.
    pub content_type: String,
    /// The handle of the title field.
    pub title_field: Option<String>,
    /// The handle of the first field whose struct is the built-in `Seo` group.
    pub seo_field: Option<String>,
    /// The content type's fields in declaration order.
    pub root: Vec<FieldPlan>,
    /// Every block type reachable from the content type, by block handle.
    pub blocks: BTreeMap<String, Vec<FieldPlan>>,
    /// Every field group reachable from the content type, by handle.
    pub structs: BTreeMap<String, Vec<FieldPlan>>,
}

/// One field of a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldPlan {
    /// The handle of the field.
    pub handle: String,
    /// The type of the field; its JSON form is the member `type` with the type's wire name.
    #[serde(rename = "type", with = "wire_type")]
    pub field_type: FieldType,
    /// A relation or asset field that holds several values.
    #[serde(default, skip_serializing_if = "is_false")]
    pub multiple: bool,
    /// A relation field declared `full`: its targets take their full form, `ResolvedRefs::full`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub full: bool,
    /// The struct handle of a struct or list field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
    /// The allowed block handles of a blocks field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow: Option<Vec<String>>,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "the signature serde's `skip_serializing_if` attribute calls"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

mod wire_type {
    use super::{Deserialize, Deserializer, FieldType, Serializer};

    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "the signature serde's `with` attribute calls"
    )]
    pub(super) fn serialize<S: Serializer>(
        field_type: &FieldType,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(field_type.wire())
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<FieldType, D::Error> {
        let wire = String::deserialize(deserializer)?;
        FieldType::from_wire(&wire)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown field type {wire:?}")))
    }
}

/// The resolved forms of a document's references on one site. Its JSON form is `PreviewRefs`:
/// `{ "leaves": { <id>: LeafRef }, "assets": { <id>: AssetRef }, "full": { <id>: LeafRef } }`,
/// where `full` is left out when it is empty.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolvedRefs {
    /// The referenced leaves in the first-level form, by identifier: their fields without the
    /// top-level blocks and rich text.
    #[serde(default)]
    pub leaves: HashMap<LeafId, LeafRef>,
    /// The referenced assets, by identifier.
    #[serde(default)]
    pub assets: HashMap<AssetId, AssetRef>,
    /// The leaves that a `full` relation refers to, in the full form: all their top-level
    /// fields, blocks and rich text included, whose own relations carry no fields.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub full: HashMap<LeafId, LeafRef>,
}

/// The output schema of `refs_resolve`: `PreviewRefs`, two objects from identifier to resolved
/// form.
impl schemars::JsonSchema for ResolvedRefs {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "PreviewRefs".into()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        "oxleaf::delivery::ResolvedRefs".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "properties": {
                "leaves": { "type": "object", "additionalProperties": { "type": "object" } },
                "assets": { "type": "object", "additionalProperties": { "type": "object" } },
                "full": { "type": "object", "additionalProperties": { "type": "object" } }
            },
            "required": ["leaves", "assets"]
        })
    }
}

/// The handle of a content type's first `Seo` field, if it has one.
pub(crate) fn seo_field(def: &ContentTypeDef) -> Option<&str> {
    def.fields
        .iter()
        .find(|field| matches!(&field.kind, FieldKind::Struct { group } if group == "seo"))
        .map(|field| field.handle.as_str())
}

/// The plan of a content type, or `None` for a handle the description does not know.
#[must_use]
pub fn props_plan(schema: &SchemaDescription, content_type: &str) -> Option<PropsPlan> {
    let def = schema.content_type(content_type)?;
    let mut plan = PropsPlan {
        content_type: def.handle.clone(),
        title_field: Some(def.title.clone()),
        seo_field: seo_field(def).map(str::to_owned),
        root: field_plans(&def.fields),
        blocks: BTreeMap::new(),
        structs: BTreeMap::new(),
    };
    reach(schema, &def.fields, &mut plan);
    Some(plan)
}

fn field_plans(fields: &[FieldDef]) -> Vec<FieldPlan> {
    fields
        .iter()
        .map(|field| {
            let (multiple, of, allow) = match &field.kind {
                FieldKind::Relation { multiple, .. } | FieldKind::Asset { multiple, .. } => {
                    (*multiple, None, None)
                }
                FieldKind::Struct { group } | FieldKind::List { group, .. } => {
                    (false, Some(group.clone()), None)
                }
                FieldKind::Blocks { blocks, .. } => (false, None, Some(blocks.clone())),
                _ => (false, None, None),
            };
            FieldPlan {
                handle: field.handle.clone(),
                field_type: field.kind.field_type(),
                multiple,
                full: matches!(field.kind, FieldKind::Relation { full: true, .. }),
                of,
                allow,
            }
        })
        .collect()
}

/// Adds every block type and field group the fields reach, once each.
fn reach(schema: &SchemaDescription, fields: &[FieldDef], plan: &mut PropsPlan) {
    for field in fields {
        match &field.kind {
            FieldKind::Blocks { blocks, .. } => {
                for handle in blocks {
                    if plan.blocks.contains_key(handle) {
                        continue;
                    }
                    let Some(block) = schema.block(handle) else {
                        continue;
                    };
                    plan.blocks
                        .insert(handle.clone(), field_plans(&block.fields));
                    reach(schema, &block.fields, plan);
                }
            }
            FieldKind::Struct { group } | FieldKind::List { group, .. } => {
                if plan.structs.contains_key(group) {
                    continue;
                }
                let Some(def) = schema.group(group) else {
                    continue;
                };
                plan.structs.insert(group.clone(), field_plans(&def.fields));
                reach(schema, &def.fields, plan);
            }
            _ => {}
        }
    }
}

/// The pure mapping of a document's fields, in the stored shape, to props values: every field of
/// the plan in its order, nothing else. A field without a value is `null`, or empty for the
/// list-valued types. References are looked up in `refs`; one that is not there is absent.
#[must_use]
pub fn map_fields(plan: &PropsPlan, fields: &Map<String, Value>, refs: &ResolvedRefs) -> PropMap {
    Mapper { plan, refs }.map(&plan.root, fields)
}

/// The props of a stored embed, of a field or of an `embed` node in rich text: its read form with
/// the poster from `refs`; `None` when it does not read.
pub(super) fn embed_props(value: &Value, refs: &ResolvedRefs) -> Option<EmbedProps> {
    let embed = crate::schema::document::read::embed(value)??;
    Some(EmbedProps {
        poster: embed
            .poster
            .and_then(|poster| refs.assets.get(&poster.asset).cloned()),
        status: embed.status.wire().to_owned(),
        provider: embed.provider,
        id: embed.id,
        url: embed.url,
        start: embed.start,
        hash: embed.hash,
        title: embed.title,
        caption: embed.caption,
        aspect_ratio: embed.aspect_ratio,
        duration: embed.duration,
    })
}

struct Mapper<'a> {
    plan: &'a PropsPlan,
    refs: &'a ResolvedRefs,
}

impl Mapper<'_> {
    fn map(&self, plans: &[FieldPlan], fields: &Map<String, Value>) -> PropMap {
        let mut mapped = PropMap::default();
        for field in plans {
            mapped.push(
                field.handle.clone(),
                self.value(field, fields.get(&field.handle)),
            );
        }
        mapped
    }

    fn value(&self, field: &FieldPlan, value: Option<&Value>) -> PropValue {
        let value = value.filter(|value| !value.is_null());
        match field.field_type {
            FieldType::Text
            | FieldType::Number
            | FieldType::Boolean
            | FieldType::DateTime
            | FieldType::Email
            | FieldType::Select => PropValue::Plain(value.cloned().unwrap_or(Value::Null)),
            FieldType::MultiSelect => {
                PropValue::Plain(value.cloned().unwrap_or_else(|| Value::Array(Vec::new())))
            }
            FieldType::Relation if field.multiple => PropValue::Leaves(
                elements(value)
                    .filter_map(|id| self.leaf(id, field.full).cloned())
                    .collect(),
            ),
            FieldType::Relation => {
                PropValue::Leaf(value.and_then(|id| self.leaf(id, field.full)).cloned())
            }
            FieldType::Asset if field.multiple => PropValue::Assets(
                elements(value)
                    .filter_map(|id| self.asset(id).cloned())
                    .collect(),
            ),
            FieldType::Asset => PropValue::Asset(value.and_then(|id| self.asset(id)).cloned()),
            FieldType::Link => PropValue::Link(value.and_then(|link| self.link(link))),
            FieldType::Embed => {
                let embed = value.and_then(|embed| embed_props(embed, self.refs));
                PropValue::Embed(embed.map(Box::new))
            }
            FieldType::RichText => {
                PropValue::RichText(value.and_then(|doc| richtext::resolve(doc, self.refs)))
            }
            FieldType::Blocks => PropValue::Blocks(
                elements(value)
                    .filter_map(|block| self.block(field, block))
                    .collect(),
            ),
            FieldType::Struct => {
                let empty = Map::new();
                let object = value.and_then(Value::as_object).unwrap_or(&empty);
                PropValue::Struct(self.map(self.struct_plan(field), object))
            }
            FieldType::List => PropValue::List(
                elements(value)
                    .filter_map(|item| {
                        let object = item.as_object()?;
                        Some(ItemProps {
                            uid: uid_of(object)?,
                            fields: self.map(self.struct_plan(field), object),
                        })
                    })
                    .collect(),
            ),
        }
    }

    /// The resolved form of a referenced leaf: for a `full` relation its full form, and its
    /// first-level form where `refs` has no full one (a relation inside a referenced leaf).
    fn leaf(&self, id: &Value, full: bool) -> Option<&LeafRef> {
        let id: LeafId = id.as_str()?.parse().ok()?;
        full.then(|| self.refs.full.get(&id))
            .flatten()
            .or_else(|| self.refs.leaves.get(&id))
    }

    fn asset(&self, id: &Value) -> Option<&AssetRef> {
        let id: AssetId = id.as_str()?.parse().ok()?;
        self.refs.assets.get(&id)
    }

    fn struct_plan(&self, field: &FieldPlan) -> &[FieldPlan] {
        field
            .of
            .as_ref()
            .and_then(|of| self.plan.structs.get(of))
            .map_or(&[], Vec::as_slice)
    }

    fn block(&self, field: &FieldPlan, block: &Value) -> Option<BlockProps> {
        let object = block.as_object()?;
        let uid = uid_of(object)?;
        let block_type = object.get("_type")?.as_str()?;
        let allowed = field
            .allow
            .as_ref()
            .is_some_and(|allow| allow.iter().any(|handle| handle == block_type));
        if !allowed {
            return None;
        }
        let plans = self.plan.blocks.get(block_type)?;
        Some(BlockProps {
            uid,
            block_type: block_type.to_owned(),
            fields: self.map(plans, object),
        })
    }

    fn link(&self, link: &Value) -> Option<LinkValue> {
        let object = link.as_object()?;
        let text = object
            .get("text")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        let new_tab = object
            .get("new_tab")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        match object.get("type")?.as_str()? {
            "page" => {
                let target = self.leaf(object.get("leaf")?, false)?;
                Some(LinkValue::Page {
                    href: page_href(target, object.get("suffix"))?,
                    text,
                    new_tab,
                    leaf: LinkedLeaf {
                        id: target.id,
                        content_type: target.content_type.clone(),
                        title: target.title.clone(),
                    },
                })
            }
            "asset" => {
                let target = self.asset(object.get("asset")?)?;
                Some(LinkValue::Asset {
                    href: sanitize_url(&target.url, UrlPolicy::Link)?,
                    text,
                    new_tab,
                    asset: target.into(),
                })
            }
            "url" => {
                let url = object.get("url")?.as_str()?;
                let href = if url.starts_with('#') && valid_suffix(url) {
                    url.to_owned()
                } else {
                    sanitize_url(url, UrlPolicy::Web)?
                };
                Some(LinkValue::Url {
                    href,
                    text,
                    new_tab,
                })
            }
            "email" => {
                let email = non_empty(object.get("email"))?;
                Some(LinkValue::Email {
                    href: format!("mailto:{email}"),
                    text,
                    new_tab: false,
                    email: email.to_owned(),
                })
            }
            "phone" => {
                let phone = non_empty(object.get("phone"))?;
                Some(LinkValue::Phone {
                    href: tel_href(phone),
                    text,
                    new_tab: false,
                    phone: phone.to_owned(),
                })
            }
            _ => None,
        }
    }
}

/// Attach the suffix to the resolved path, including during an unsaved preview.
pub(super) fn page_href(target: &LeafRef, suffix: Option<&Value>) -> Option<String> {
    let mut href = target.href.clone()?;
    if let Some(value) = suffix.filter(|value| !value.is_null()) {
        let suffix = value.as_str()?;
        if !suffix.is_empty() && !valid_suffix(suffix) {
            return None;
        }
        href.push_str(suffix);
    }
    Some(href)
}

fn non_empty(value: Option<&Value>) -> Option<&str> {
    value?.as_str().filter(|text| !text.is_empty())
}

/// The elements of an array value; none for anything else.
fn elements(value: Option<&Value>) -> impl Iterator<Item = &Value> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flat_map(|array| array.iter())
}

fn uid_of(object: &Map<String, Value>) -> Option<Uuid> {
    Uuid::parse_str(object.get("_uid")?.as_str()?).ok()
}

/// `tel:` and the digits of a phone number, with a leading `+` kept.
pub(crate) fn tel_href(phone: &str) -> String {
    let plus = if phone.trim_start().starts_with('+') {
        "+"
    } else {
        ""
    };
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    format!("tel:{plus}{digits}")
}
