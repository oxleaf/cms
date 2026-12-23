//! The references of a document and the schema path of a field path. Both work on the read form, so
//! they see exactly what `read` returns: blocks and items that the read form leaves out have no
//! references and no schema path.

use std::borrow::Cow;
use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{read, rich_text};
use crate::id::{AssetId, LeafId};
use crate::schema::description::{ContentTypeDef, FieldDef, FieldKind};
use crate::schema::path::FieldPath;
use crate::schema::values::Link;
use crate::schema::{Fields, SchemaDescription, SchemaError};

/// The target of a reference: a leaf or an asset.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum RefTarget {
    /// A leaf, by its identifier.
    Leaf(LeafId),
    /// An asset, by its identifier.
    Asset(AssetId),
}

/// How a document refers to its target. Wire forms: `relation`, `asset`, `link`,
/// `rich-text-link`, `rich-text-image`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RefVia {
    /// A relation field.
    Relation,
    /// An asset field.
    Asset,
    /// A link field of type `page` or `asset`.
    Link,
    /// A `page` or `asset` link mark in rich text.
    RichTextLink,
    /// An `image` node in rich text, or the poster of an `embed` node there.
    RichTextImage,
}

impl RefVia {
    /// The wire form.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            RefVia::Relation => "relation",
            RefVia::Asset => "asset",
            RefVia::Link => "link",
            RefVia::RichTextLink => "rich-text-link",
            RefVia::RichTextImage => "rich-text-image",
        }
    }
}

/// One reference found in a document.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Reference {
    /// The field that holds the reference.
    pub field: FieldPath,
    /// The schema path of `field`: block identifiers replaced by their block type handles, list
    /// item identifiers removed.
    pub schema_path: String,
    /// What the reference points at.
    pub target: RefTarget,
    /// How the document refers to the target.
    pub via: RefVia,
}

impl Link {
    /// References use the stored identifier, independent of the current path or file URL.
    pub(super) fn reference(&self) -> Option<RefTarget> {
        match self {
            Self::Page { leaf, .. } => Some(RefTarget::Leaf(*leaf)),
            Self::Asset { asset, .. } => Some(RefTarget::Asset(*asset)),
            Self::Url { .. } | Self::Phone { .. } | Self::Email { .. } => None,
        }
    }
}

impl SchemaDescription {
    /// The references of a stored document, found on its read form, in document order: every
    /// leaf of a relation field, every asset of an asset field, a `page` or `asset` link field,
    /// the poster of an embed field, and in rich text the target of every such link mark, the
    /// asset of every `image` node and the poster of every `embed` node, at any depth of blocks,
    /// lists and embedded structs, one entry per distinct pair of field path and target. Nothing
    /// is looked up: a reference to a target
    /// that no longer exists is still returned.
    ///
    /// # Errors
    ///
    /// [`SchemaError::UnknownContentType`] for a content type the description does not know.
    pub fn references(
        &self,
        content_type: &str,
        document: &Fields,
    ) -> Result<Vec<Reference>, SchemaError> {
        let def = self.known(content_type)?;
        Ok(self.collect(&def.fields, document, false).references)
    }

    /// The input for [`apply`](Self::apply), its references and the paths of its embed fields and
    /// of its rich text fields with an `embed` node. New items need their identifiers before the
    /// read form can see them. An embed's poster comes from the input itself, in either shape (an
    /// asset identifier or `{ asset, source }`), even for a URL without a provider and id.
    pub(crate) fn prepare_input<'i>(
        &self,
        def: &ContentTypeDef,
        input: &'i Fields,
    ) -> (Cow<'i, Fields>, Vec<Reference>, Vec<EmbedField>) {
        let input = self.input_with_uids(&def.fields, input, 0);
        let found = self.collect(&def.fields, &input, true);
        (input, found.references, found.embeds)
    }

    /// The embed fields of a stored document that have a video, and its rich text fields with one.
    pub(crate) fn embed_fields(&self, def: &ContentTypeDef, stored: &Fields) -> Vec<EmbedField> {
        self.collect(&def.fields, stored, true).embeds
    }

    /// Collect from the read form, with access to the original values for input posters.
    fn collect(&self, fields: &[FieldDef], document: &Fields, input: bool) -> Found {
        let read = self.read_fields(fields, document);
        let mut found = Found::default();
        self.references_in(
            fields,
            &read,
            input.then_some(document),
            &FieldPath::root(),
            &FieldPath::root(),
            &mut found,
        );
        found
    }

    /// The schema path of a field path: the same path with every block `_uid` replaced by that
    /// block's type handle and every list item `_uid` removed (`blocks.cta.link`, `items.link`).
    /// The empty path is the document itself, whose schema path is empty too.
    ///
    /// Returns `None` when the path does not exist in the document's read form: a segment that is
    /// not a field there, a `_uid` of no block or item of the read form (they are matched as
    /// written, so in lowercase), or a segment below a value that holds no fields.
    ///
    /// # Errors
    ///
    /// [`SchemaError::UnknownContentType`] for a content type the description does not know.
    pub fn schema_path(
        &self,
        content_type: &str,
        document: &Fields,
        path: &FieldPath,
    ) -> Result<Option<String>, SchemaError> {
        let def = self.known(content_type)?;
        let read = self.read_fields(&def.fields, document);
        Ok(self.locate(&def.fields, &read, path))
    }

    /// The references of an object that holds `fields` (in its read form), at `path`, whose
    /// schema path is `schema`. `input` is the same object as a write's input gave it, when the
    /// references are those of an input.
    fn references_in(
        &self,
        fields: &[FieldDef],
        object: &Map<String, Value>,
        input: Option<&Map<String, Value>>,
        path: &FieldPath,
        schema: &FieldPath,
        found: &mut Found,
    ) {
        for field in fields {
            let Some(value) = object.get(&field.handle) else {
                continue;
            };
            let given = input.and_then(|input| input.get(&field.handle));
            let path = path.child(&field.handle);
            let schema = schema.child(&field.handle);
            match &field.kind {
                FieldKind::Relation { .. } => {
                    for id in identifiers(value)
                        .into_iter()
                        .filter_map(|id| LeafId::from_uuid(id).ok())
                    {
                        found.add(&path, &schema, RefTarget::Leaf(id), RefVia::Relation);
                    }
                }
                FieldKind::Asset { .. } => {
                    for id in identifiers(value)
                        .into_iter()
                        .filter_map(|id| AssetId::from_uuid(id).ok())
                    {
                        found.add(&path, &schema, RefTarget::Asset(id), RefVia::Asset);
                    }
                }
                FieldKind::Link { .. } => {
                    if let Some(Some(link)) = read::link(value)
                        && let Some(target) = link.reference()
                    {
                        found.add(&path, &schema, target, RefVia::Link);
                    }
                }
                // An embed's poster is an asset usage like an asset field's. An input may give
                // only the URL, which its read form does not take, and the poster as an asset
                // identifier.
                FieldKind::Embed => {
                    if given.is_some_and(Value::is_object) {
                        found.embeds.push(EmbedField {
                            path: path.clone(),
                            rich_text: false,
                        });
                    }
                    let poster = if input.is_some() {
                        given
                            .and_then(|embed| embed.get("poster"))
                            .and_then(super::references::poster_input)
                    } else {
                        read::embed(value).flatten().and_then(|embed| embed.poster)
                    };
                    if let Some(poster) = poster {
                        found.add(
                            &path,
                            &schema,
                            RefTarget::Asset(poster.asset),
                            RefVia::Asset,
                        );
                    }
                }
                FieldKind::Struct { group } => {
                    if let Some(object) = value.as_object() {
                        let fields = self.group_fields(group);
                        let given = given.and_then(Value::as_object);
                        self.references_in(fields, object, given, &path, &schema, found);
                    }
                }
                FieldKind::Blocks { .. } | FieldKind::List { .. } => {
                    for item in value.as_array().into_iter().flatten() {
                        let Some(at) = self.item_of(&field.kind, item, &schema) else {
                            continue;
                        };
                        let given = given.and_then(|items| given_item(items, at.uid));
                        let path = path.child(at.uid);
                        self.references_in(at.fields, at.object, given, &path, &at.schema, found);
                    }
                }
                // Every page or asset link mark, image node and poster, at the rich text field's
                // path. As above, the read form does not take an input's `embed` node.
                FieldKind::RichText(_) => {
                    rich_text::references(value, &mut |target, via| {
                        found.add(&path, &schema, target, via);
                    });
                    let embeds = given.map(rich_text::embeds).unwrap_or_default();
                    if !embeds.is_empty() {
                        found.embeds.push(EmbedField {
                            path: path.clone(),
                            rich_text: true,
                        });
                    }
                    for poster in embeds
                        .into_iter()
                        .filter_map(|embed| embed.get("poster"))
                        .filter_map(super::references::poster_input)
                    {
                        found.add(
                            &path,
                            &schema,
                            RefTarget::Asset(poster.asset),
                            RefVia::RichTextImage,
                        );
                    }
                }
                FieldKind::Text { .. }
                | FieldKind::Number { .. }
                | FieldKind::Boolean
                | FieldKind::DateTime { .. }
                | FieldKind::Email
                | FieldKind::Select { .. }
                | FieldKind::MultiSelect { .. } => {}
            }
        }
    }

    /// A block or list item of the read form of a collection field whose schema path is
    /// `schema`; `None` for an element that is not one.
    fn item_of<'d>(
        &'d self,
        kind: &FieldKind,
        item: &'d Value,
        schema: &FieldPath,
    ) -> Option<ItemAt<'d>> {
        let object = item.as_object()?;
        let uid = object.get("_uid")?.as_str()?;
        let (schema, fields) = match kind {
            FieldKind::List { group, .. } => (schema.clone(), self.group_fields(group)),
            _ => {
                let block_type = read::block_type(object)?;
                (schema.child(block_type), self.block_fields(block_type))
            }
        };
        Some(ItemAt {
            uid,
            schema,
            fields,
            object,
        })
    }

    /// The schema path of `path` in an object that holds `fields` (a document in its read form).
    fn locate(
        &self,
        fields: &[FieldDef],
        object: &Map<String, Value>,
        path: &FieldPath,
    ) -> Option<String> {
        let mut segments = path.segments();
        let mut schema = FieldPath::root();
        let (mut fields, mut object) = (fields, object);
        while let Some(handle) = segments.next() {
            let field = fields.iter().find(|field| field.handle == handle)?;
            let value = object.get(handle)?;
            schema = schema.child(handle);
            match &field.kind {
                FieldKind::Struct { group } => {
                    fields = self.group_fields(group);
                    object = value.as_object()?;
                }
                FieldKind::Blocks { .. } | FieldKind::List { .. } => {
                    let Some(uid) = segments.next() else {
                        break;
                    };
                    let item = value
                        .as_array()?
                        .iter()
                        .find(|item| item.get("_uid").and_then(Value::as_str) == Some(uid))?;
                    let at = self.item_of(&field.kind, item, &schema)?;
                    schema = at.schema;
                    fields = at.fields;
                    object = at.object;
                }
                // A value without fields: the path ends here or does not exist.
                _ => return segments.next().is_none().then(|| schema.to_string()),
            }
        }
        Some(schema.to_string())
    }
}

/// A block or list item of a read form: its `_uid`, its schema path, the fields of its type and
/// its object.
struct ItemAt<'d> {
    uid: &'d str,
    schema: FieldPath,
    fields: &'d [FieldDef],
    object: &'d Map<String, Value>,
}

/// A field that holds videos. Its kind comes from the schema, never from the shape of a value.
pub(crate) struct EmbedField {
    pub(crate) path: FieldPath,
    /// A rich text with `embed` nodes; otherwise an embed field.
    pub(crate) rich_text: bool,
}

/// The references found so far, each distinct pair of field path and target once.
#[derive(Default)]
struct Found {
    references: Vec<Reference>,
    /// The fields with input embeds, including the ones without a poster yet.
    embeds: Vec<EmbedField>,
    seen: HashSet<(FieldPath, RefTarget)>,
}

impl Found {
    fn add(&mut self, path: &FieldPath, schema: &FieldPath, target: RefTarget, via: RefVia) {
        if self.seen.insert((path.clone(), target)) {
            self.references.push(Reference {
                field: path.clone(),
                schema_path: schema.to_string(),
                target,
                via,
            });
        }
    }
}

/// The block or list item of an input collection whose `_uid` is `uid` (a read form's); the input
/// may spell it in either case.
fn given_item<'i>(items: &'i Value, uid: &str) -> Option<&'i Map<String, Value>> {
    let uid = crate::id::parse_uuid(uid)?;
    items
        .as_array()?
        .iter()
        .filter_map(Value::as_object)
        .find(|item| read::item_uid(item) == Some(uid))
}

/// The identifiers of a relation or asset value in its read form: a string, `null` or an array
/// of strings.
fn identifiers(value: &Value) -> Vec<uuid::Uuid> {
    match value {
        Value::Array(elements) => elements.iter().filter_map(read::identifier).collect(),
        value => read::identifier(value).into_iter().collect(),
    }
}
