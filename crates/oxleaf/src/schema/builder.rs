//! Building the description from the registered Rust types, and its boot validation.

use std::any::TypeId;

use super::description::{
    BlockDef, ContentTypeDef, FieldDef, FieldKind, GroupDef, PickerGroup, SchemaDescription,
    SiteGroupPanels,
};
use super::error::{SchemaError, SchemaErrors};
use super::label::Label;
use super::{Block, BlockSet, ContentType, FieldGroup};

/// What a `BlockSet` declares: its allowed blocks in variant order and its picker groups in
/// display order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockSetDef {
    /// The handles of the allowed blocks, in variant order.
    pub blocks: Vec<String>,
    /// The picker groups, in display order.
    pub groups: Vec<PickerGroup>,
}

/// Collects the definitions that the generated `describe` functions hand it.
///
/// It records a type's handle before it descends into the type's fields, and a type whose handle
/// is recorded is not described again, so recursive models terminate. Two different Rust types of
/// one kind with the same handle are a `DuplicateHandle` error of [`build`](Self::build).
#[derive(Debug, Default)]
pub struct SchemaBuilder {
    content_types: Vec<Entry<ContentTypeDef>>,
    blocks: Vec<Entry<BlockDef>>,
    groups: Vec<Entry<GroupDef>>,
    errors: Vec<SchemaError>,
}

/// One recorded type: its definition is `None` while its fields are being described.
#[derive(Debug)]
struct Entry<T> {
    type_id: TypeId,
    handle: String,
    label: Label,
    def: Option<T>,
}

/// The three kinds of types, each its own handle namespace.
#[derive(Clone, Copy)]
enum Kind {
    ContentType,
    Block,
    Group,
}

impl Kind {
    const fn wire(self) -> &'static str {
        match self {
            Kind::ContentType => "content-type",
            Kind::Block => "block",
            Kind::Group => "group",
        }
    }
}

impl SchemaBuilder {
    /// An empty builder.
    #[must_use]
    pub fn new() -> SchemaBuilder {
        SchemaBuilder::default()
    }

    /// Adds a content type and every block and field group it reaches.
    pub fn content_type<T: ContentType>(&mut self) -> &mut Self {
        T::describe(self);
        self
    }

    /// Adds a block and what it reaches; returns its handle.
    pub fn block<T: Block>(&mut self) -> String {
        T::describe(self);
        T::HANDLE.to_owned()
    }

    /// Adds a field group and what it reaches; returns its handle.
    pub fn group<T: FieldGroup>(&mut self) -> String {
        T::describe(self);
        T::HANDLE.to_owned()
    }

    /// Adds the blocks of a block set; returns what the set declares.
    pub fn block_set<E: BlockSet>(&mut self) -> BlockSetDef {
        E::describe(self)
    }

    /// The fields of a field group that is fully described.
    pub(crate) fn group_fields(&self, handle: &str) -> Option<&[FieldDef]> {
        self.groups
            .iter()
            .find(|entry| entry.handle == handle)
            .and_then(|entry| entry.def.as_ref())
            .map(|def| def.fields.as_slice())
    }

    /// The label of a recorded field group.
    pub(crate) fn group_label(&self, handle: &str) -> Option<&Label> {
        self.groups
            .iter()
            .find(|entry| entry.handle == handle)
            .map(|entry| &entry.label)
    }

    /// Starts describing a content type. False when the type is recorded already, or when another
    /// Rust type has its handle (then the error is noted); the caller then describes nothing.
    #[doc(hidden)]
    pub fn __enter_content_type(&mut self, type_id: TypeId, handle: &str, label: &Label) -> bool {
        enter(
            &mut self.content_types,
            &mut self.errors,
            Kind::ContentType,
            type_id,
            handle,
            label,
        )
    }

    #[doc(hidden)]
    pub fn __finish_content_type(&mut self, type_id: TypeId, def: ContentTypeDef) {
        finish(&mut self.content_types, type_id, def);
    }

    #[doc(hidden)]
    pub fn __enter_block(&mut self, type_id: TypeId, handle: &str, label: &Label) -> bool {
        enter(
            &mut self.blocks,
            &mut self.errors,
            Kind::Block,
            type_id,
            handle,
            label,
        )
    }

    #[doc(hidden)]
    pub fn __finish_block(&mut self, type_id: TypeId, def: BlockDef) {
        finish(&mut self.blocks, type_id, def);
    }

    #[doc(hidden)]
    pub fn __enter_group(&mut self, type_id: TypeId, handle: &str, label: &Label) -> bool {
        enter(
            &mut self.groups,
            &mut self.errors,
            Kind::Group,
            type_id,
            handle,
            label,
        )
    }

    #[doc(hidden)]
    pub fn __finish_group(&mut self, type_id: TypeId, def: GroupDef) {
        finish(&mut self.groups, type_id, def);
    }

    /// Builds the description without panels and validates it.
    ///
    /// # Errors
    ///
    /// Returns every error that the registered types have.
    pub fn build(self) -> Result<SchemaDescription, SchemaErrors> {
        let (description, errors) = self.into_parts(Vec::new());
        validate(description, errors)
    }

    /// The description with the panels of every site group, not yet validated, and the
    /// duplicate handles found while describing.
    pub(crate) fn into_parts(
        self,
        panels: Vec<SiteGroupPanels>,
    ) -> (SchemaDescription, Vec<SchemaError>) {
        let description = SchemaDescription::from_parts(
            defs(self.content_types),
            defs(self.blocks),
            defs(self.groups),
            panels,
        );
        (description, self.errors)
    }
}

/// The finished definitions of recorded types.
fn defs<T>(entries: Vec<Entry<T>>) -> Vec<T> {
    entries.into_iter().filter_map(|entry| entry.def).collect()
}

fn enter<T>(
    entries: &mut Vec<Entry<T>>,
    errors: &mut Vec<SchemaError>,
    kind: Kind,
    type_id: TypeId,
    handle: &str,
    label: &Label,
) -> bool {
    if entries.iter().any(|entry| entry.type_id == type_id) {
        return false;
    }
    if entries.iter().any(|entry| entry.handle == handle) {
        let error = SchemaError::DuplicateHandle {
            kind: kind.wire(),
            handle: handle.to_owned(),
        };
        if !errors.contains(&error) {
            errors.push(error);
        }
        return false;
    }
    entries.push(Entry {
        type_id,
        handle: handle.to_owned(),
        label: label.clone(),
        def: None,
    });
    true
}

fn finish<T>(entries: &mut [Entry<T>], type_id: TypeId, def: T) {
    if let Some(entry) = entries.iter_mut().find(|entry| entry.type_id == type_id) {
        entry.def = Some(def);
    }
}

/// The description when it passes the checks, else every error.
fn validate(
    description: SchemaDescription,
    mut errors: Vec<SchemaError>,
) -> Result<SchemaDescription, SchemaErrors> {
    check(&description, &mut errors);
    if errors.is_empty() {
        Ok(description)
    } else {
        Err(SchemaErrors(errors))
    }
}

/// The checks on a description whose types come from Rust types or from JSON: duplicate handles,
/// unknown children and unknown relation targets, in that order.
pub(crate) fn check(description: &SchemaDescription, errors: &mut Vec<SchemaError>) {
    duplicates(description, errors);
    let is_content_type = |handle: &str| description.content_type(handle).is_some();

    for content_type in description.content_types() {
        for child in &content_type.children {
            if !is_content_type(child) {
                errors.push(SchemaError::UnknownChild {
                    content_type: content_type.handle.clone(),
                    child: child.clone(),
                });
            }
        }
    }

    let owners = description
        .content_types()
        .iter()
        .map(|def| (format!("content-type.{}", def.handle), &def.fields))
        .chain(
            description
                .blocks()
                .iter()
                .map(|def| (format!("block.{}", def.handle), &def.fields)),
        )
        .chain(
            description
                .groups()
                .iter()
                .map(|def| (format!("group.{}", def.handle), &def.fields)),
        );
    for (owner, fields) in owners {
        for field in fields {
            if let FieldKind::Relation { to, .. } = &field.kind {
                for target in to.iter().filter(|target| !is_content_type(target)) {
                    errors.push(SchemaError::UnknownRelationTarget {
                        owner: owner.clone(),
                        field: field.handle.clone(),
                        target: target.clone(),
                    });
                }
            }
        }
    }
}

/// Handles that appear twice in one kind of a description read from JSON. The builder never
/// produces such a description: it reports the duplicate and keeps the first type.
fn duplicates(description: &SchemaDescription, errors: &mut Vec<SchemaError>) {
    let kinds: [(Kind, Vec<&str>); 3] = [
        (
            Kind::ContentType,
            description
                .content_types()
                .iter()
                .map(|def| def.handle.as_str())
                .collect(),
        ),
        (
            Kind::Block,
            description
                .blocks()
                .iter()
                .map(|def| def.handle.as_str())
                .collect(),
        ),
        (
            Kind::Group,
            description
                .groups()
                .iter()
                .map(|def| def.handle.as_str())
                .collect(),
        ),
    ];
    for (kind, handles) in kinds {
        // The handles are sorted, so a duplicate follows its first occurrence.
        for pair in handles.windows(2) {
            let error = SchemaError::DuplicateHandle {
                kind: kind.wire(),
                handle: pair[1].to_owned(),
            };
            if pair[0] == pair[1] && !errors.contains(&error) {
                errors.push(error);
            }
        }
    }
}
