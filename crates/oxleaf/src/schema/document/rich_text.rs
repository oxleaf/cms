//! Rich text input (docs/spec/content-model.md 7.3 to 7.5): the nodes and marks of the beta, the
//! rules a rich text value must pass on write, and the references it holds (5.6).
//!
//! **One problem per value, in a fixed walk order (plan D7).** 7.5 says `apply` reports the first
//! structural problem of a rich text value and stops checking that value. Oxleaf applies that to
//! every rule of 7.5: a rich text value yields at most one problem, the first in this depth-first
//! walk. For each node, in order:
//!
//! 1. its `type` is in the table of 7.3 (`unknown_node`; a `content` element that is not an
//!    object at all is `invalid_content` at that element);
//! 2. the field's profile allows it (`node_not_allowed`);
//! 3. its `content`, and for a text node its `marks`, are arrays when present (`invalid_content`
//!    at the node);
//! 4. its attributes (`invalid_attr`);
//! 5. for a text node, its marks one by one (`unknown_mark`, `mark_not_allowed`, for a `link` the
//!    link object (`invalid_attr`), `validation.linkType` and the URL, email and phone rules of
//!    6.10), then `code` with another mark or a mark inside `codeBlock` (`invalid_marks`);
//! 6. for a text node, its `text` (`invalid_text`, then the string rule of 5.4:
//!    `validation.controlCharacter`);
//! 7. the depth limit (`too_deep`);
//! 8. the lookups: a `page` link mark to a leaf `refs` knows as non-routable
//!    (`validation.targetType`), an `image` whose asset `refs` knows as not an image
//!    (`validation.assetType`);
//! 9. each child, walked completely, in order;
//! 10. only then the node's content expression against its children (`invalid_content`, `at` the
//!     first child that does not fit, or the node itself when a required child is missing).
//!
//! So a child's own problem comes before its parent's content expression (AC-RTEXT-07, AC-RTEXT-10).
//! The admin mirrors this order.
//!
//! Validation runs on the input as given; canonicalization (7.4, `canonical.rs`) runs after it.
//! What 7.4 drops or repairs is never a problem: extra members, attributes the table does not
//! list, a missing attribute that has a default, duplicate marks, marks on a node that is not
//! `text` (dropped without being checked, AC-RTEXT-26), a `doc` without content, and empty text
//! nodes (they are left out when a content expression is matched).

use serde_json::{Map, Value};

use super::apply::{Check, has_control_character};
use super::canonical::canonical;
use super::read;
use super::references::{LinkInput, parse_link, target_problem, type_of};
use super::refs::{RefTarget, RefVia};
use crate::id::AssetId;
use crate::schema::description::AssetKind;
use crate::schema::messages::{
    ASSET_TYPE, CONTROL_CHARACTER, LINK_TYPE, RICH_TEXT, TARGET_TYPE, TYPE,
};
use crate::schema::path::FieldPath;
use crate::schema::problem::{Problem, Tier};
use crate::schema::rich_text::RichTextProfile;
use crate::schema::values::{Link, RichText};

/// The deepest level a node may have below `doc`, which is level 0 (7.5).
pub(crate) const MAX_DEPTH: usize = 32;

/// The largest `start` of an `orderedList` (7.3).
pub(crate) const MAX_LIST_START: i64 = 99_999;

/// The longest `language` of a `codeBlock` (7.3).
const MAX_LANGUAGE_LEN: usize = 32;

/// The reasons of `validation.richText` (7.5).
pub(crate) mod reason {
    pub(crate) const NOT_A_DOCUMENT: &str = "not_a_document";
    pub(crate) const UNKNOWN_NODE: &str = "unknown_node";
    pub(crate) const NODE_NOT_ALLOWED: &str = "node_not_allowed";
    pub(crate) const UNKNOWN_MARK: &str = "unknown_mark";
    pub(crate) const MARK_NOT_ALLOWED: &str = "mark_not_allowed";
    pub(crate) const INVALID_MARKS: &str = "invalid_marks";
    pub(crate) const INVALID_CONTENT: &str = "invalid_content";
    pub(crate) const INVALID_ATTR: &str = "invalid_attr";
    pub(crate) const INVALID_TEXT: &str = "invalid_text";
    pub(crate) const TOO_DEEP: &str = "too_deep";
}

// --- The nodes and marks of 7.3 ------------------------------------------------------------------

/// A node type of the table of 7.3. The beta has these and no others (TC-MODEL-06, TC-MODEL-07).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Node {
    Doc,
    Paragraph,
    Heading,
    BulletList,
    OrderedList,
    ListItem,
    Blockquote,
    CodeBlock,
    HorizontalRule,
    Image,
    HardBreak,
    Text,
}

/// The group of a node type (7.3): what a content expression asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Group {
    Block,
    Inline,
    /// `doc` and `listItem`, which only their own positions take.
    None,
}

/// The content expression of a node type (7.3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Content {
    /// `doc`: `block+`. A `doc` without content is not a problem: 7.4 step 1 makes it the empty
    /// document. So it is checked as `block*`.
    Document,
    /// `block+`.
    Blocks,
    /// `inline*`.
    Inline,
    /// `listItem+`.
    ListItems,
    /// `paragraph block*`.
    ParagraphThenBlocks,
    /// `text*`.
    Texts,
    /// No content.
    Nothing,
}

impl Node {
    pub(crate) const ALL: [Node; 12] = [
        Node::Doc,
        Node::Paragraph,
        Node::Heading,
        Node::BulletList,
        Node::OrderedList,
        Node::ListItem,
        Node::Blockquote,
        Node::CodeBlock,
        Node::HorizontalRule,
        Node::Image,
        Node::HardBreak,
        Node::Text,
    ];

    /// The `type` of the node in the stored value.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Node::Doc => "doc",
            Node::Paragraph => "paragraph",
            Node::Heading => "heading",
            Node::BulletList => "bulletList",
            Node::OrderedList => "orderedList",
            Node::ListItem => "listItem",
            Node::Blockquote => "blockquote",
            Node::CodeBlock => "codeBlock",
            Node::HorizontalRule => "horizontalRule",
            Node::Image => "image",
            Node::HardBreak => "hardBreak",
            Node::Text => "text",
        }
    }

    /// The node type of a `type`; `None` for a type the table of 7.3 does not have.
    pub(crate) fn from_name(name: &str) -> Option<Node> {
        Node::ALL.into_iter().find(|node| node.name() == name)
    }

    /// The node type of a node: an object whose `type` is in the table of 7.3.
    pub(crate) fn of(value: &Value) -> Option<Node> {
        value
            .get("type")
            .and_then(Value::as_str)
            .and_then(Node::from_name)
    }

    pub(crate) const fn group(self) -> Group {
        match self {
            Node::Paragraph
            | Node::Heading
            | Node::BulletList
            | Node::OrderedList
            | Node::Blockquote
            | Node::CodeBlock
            | Node::HorizontalRule
            | Node::Image => Group::Block,
            Node::HardBreak | Node::Text => Group::Inline,
            Node::Doc | Node::ListItem => Group::None,
        }
    }

    pub(crate) const fn content(self) -> Content {
        match self {
            Node::Doc => Content::Document,
            Node::Paragraph | Node::Heading => Content::Inline,
            Node::BulletList | Node::OrderedList => Content::ListItems,
            Node::ListItem => Content::ParagraphThenBlocks,
            Node::Blockquote => Content::Blocks,
            Node::CodeBlock => Content::Texts,
            Node::HorizontalRule | Node::Image | Node::HardBreak | Node::Text => Content::Nothing,
        }
    }

    /// Whether the profile allows the node: `doc`, `paragraph` and `text` always, every other
    /// node when the profile lists it (7.2).
    pub(crate) fn allowed(self, profile: &RichTextProfile) -> bool {
        matches!(self, Node::Doc | Node::Paragraph | Node::Text)
            || profile.nodes.iter().any(|node| node == self.name())
    }
}

/// A mark type of the table of 7.3.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mark {
    Link,
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
}

impl Mark {
    pub(crate) const ALL: [Mark; 6] = [
        Mark::Link,
        Mark::Bold,
        Mark::Italic,
        Mark::Underline,
        Mark::Strike,
        Mark::Code,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Mark::Link => "link",
            Mark::Bold => "bold",
            Mark::Italic => "italic",
            Mark::Underline => "underline",
            Mark::Strike => "strike",
            Mark::Code => "code",
        }
    }

    /// The mark type of a mark: an object whose `type` is in the table of 7.3.
    pub(crate) fn of(value: &Value) -> Option<Mark> {
        let name = value.get("type").and_then(Value::as_str)?;
        Mark::ALL.into_iter().find(|mark| mark.name() == name)
    }

    /// Whether the profile lists the mark (7.2).
    pub(crate) fn allowed(self, profile: &RichTextProfile) -> bool {
        profile.marks.iter().any(|mark| mark == self.name())
    }
}

/// The link of a `link` mark: its attributes read as the link object of 6.10 without `text`
/// (7.3). `None` when they are not a link object with a target.
pub(crate) fn mark_link(mark: &Value) -> Option<Link> {
    match mark.get("attrs") {
        Some(Value::Object(attrs)) => match parse_link(attrs, false) {
            LinkInput::Complete(link) => Some(link),
            LinkInput::Malformed | LinkInput::Incomplete(_) => None,
        },
        _ => None,
    }
}

/// A valid `language` of a `codeBlock` (7.3): `^[a-z0-9-]{1,32}$`.
pub(crate) fn valid_language(language: &str) -> bool {
    (1..=MAX_LANGUAGE_LEN).contains(&language.len())
        && language
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

// --- Input -----------------------------------------------------------------------------------------

impl Check<'_> {
    /// Rich text (6.3, 7.4, 7.5): `null` is the empty document; an object is checked by the rules
    /// of 7.5 against the field's profile and stored in its canonical form (7.4); anything else
    /// is `validation.type`. A value gets at most one problem, the first of the walk of plan D7,
    /// at the field's path. A structural problem (`validation.richText`) means the value has no
    /// canonical form (`None`); after any other problem the value still has one, so the publish
    /// tier sees it, as for the other field types.
    pub(crate) fn rich_text(
        &mut self,
        profile: &RichTextProfile,
        input: &Value,
        path: &FieldPath,
    ) -> Option<Value> {
        match input {
            Value::Null => return Some(RichText::empty().as_value().clone()),
            Value::Object(_) => {}
            _ => {
                self.invalid(path, TYPE);
                return None;
            }
        }
        let description = self.description;
        let mark_order = &description.rich_text().mark_order;
        let violation = Walk {
            check: self,
            profile,
        }
        .document(input)
        .err();
        match violation {
            None => Some(canonical(input, mark_order)),
            Some(Violation::Structure { reason, at }) => {
                self.report(
                    Problem::new(path.clone(), RICH_TEXT, Tier::Save)
                        .with("reason", reason)
                        .with("at", at),
                );
                None
            }
            Some(Violation::Rule(key)) => {
                let value = canonical(input, mark_order);
                self.invalid(path, key);
                Some(value)
            }
        }
    }
}

/// The first problem of a rich text value.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Violation {
    /// `validation.richText` with its reason and the JSON Pointer of the node.
    Structure { reason: &'static str, at: String },
    /// Another key of 7.5, without arguments: `validation.controlCharacter`,
    /// `validation.linkType`, `validation.url`, `validation.email`, `validation.phone`,
    /// `validation.targetType`, `validation.assetType`.
    Rule(&'static str),
}

fn structure(reason: &'static str, at: &str) -> Violation {
    Violation::Structure {
        reason,
        at: at.to_owned(),
    }
}

/// The walk of plan D7 over one rich text value.
struct Walk<'w, 'a> {
    check: &'w Check<'a>,
    profile: &'w RichTextProfile,
}

impl Walk<'_, '_> {
    /// The rules of 7.5 for a value that is an object: its root must be a `doc`.
    fn document(&self, value: &Value) -> Result<(), Violation> {
        if Node::of(value) != Some(Node::Doc) {
            return Err(structure(reason::NOT_A_DOCUMENT, ""));
        }
        self.node(value, "", 0, None)
    }

    /// The rules of one node at the JSON Pointer `at` and `level` levels below `doc`, then those
    /// of its children, then its content expression. `parent` is the type of the node that holds
    /// it.
    fn node(
        &self,
        value: &Value,
        at: &str,
        level: usize,
        parent: Option<Node>,
    ) -> Result<(), Violation> {
        let Some(object) = value.as_object() else {
            // Not a node at all: content that does not match.
            return Err(structure(reason::INVALID_CONTENT, at));
        };
        let Some(node) = Node::of(value) else {
            return Err(structure(reason::UNKNOWN_NODE, at));
        };
        if !node.allowed(self.profile) {
            return Err(structure(reason::NODE_NOT_ALLOWED, at));
        }
        let children =
            array(object, "content").ok_or_else(|| structure(reason::INVALID_CONTENT, at))?;
        // Marks on a node that is not `text` are dropped by 7.4 step 5 without being checked.
        let marks = if node == Node::Text {
            array(object, "marks").ok_or_else(|| structure(reason::INVALID_CONTENT, at))?
        } else {
            &[]
        };
        self.attributes(node, object, at)?;
        if node == Node::Text {
            self.marks(marks, parent == Some(Node::CodeBlock), at)?;
            match object.get("text") {
                Some(Value::String(text)) => {
                    if has_control_character(text) {
                        return Err(Violation::Rule(CONTROL_CHARACTER));
                    }
                }
                _ => return Err(structure(reason::INVALID_TEXT, at)),
            }
        }
        if level > MAX_DEPTH {
            return Err(structure(reason::TOO_DEEP, at));
        }
        self.lookups(node, object, marks)?;
        for (index, child) in children.iter().enumerate() {
            self.node(
                child,
                &format!("{at}/content/{index}"),
                level + 1,
                Some(node),
            )?;
        }
        self.content(node, children, at)
    }

    /// The attributes of a node (7.3): `level` of a `heading` (an integer in the profile's
    /// heading levels), `start` of an `orderedList` (an integer from 1 to 99,999, or missing),
    /// `language` of a `codeBlock` (`null`, a string matching `^[a-z0-9-]{1,32}$`, or missing) and
    /// `asset` of an `image` (a UUID string). A node type without attributes ignores `attrs`
    /// (7.4 step 3 drops them); on a node type with attributes, `attrs` must be an object when it
    /// is present. Attributes the table does not list are dropped, never checked.
    fn attributes(
        &self,
        node: Node,
        object: &Map<String, Value>,
        at: &str,
    ) -> Result<(), Violation> {
        let attrs = match object.get("attrs") {
            None => None,
            Some(Value::Object(attrs)) => Some(attrs),
            Some(_) => {
                return match node {
                    Node::Heading | Node::OrderedList | Node::CodeBlock | Node::Image => {
                        Err(structure(reason::INVALID_ATTR, at))
                    }
                    _ => Ok(()),
                };
            }
        };
        let attr = |name: &str| attrs.and_then(|attrs| attrs.get(name));
        let valid = match node {
            Node::Heading => attr("level").and_then(read::integer).is_some_and(|level| {
                self.profile
                    .heading_levels
                    .iter()
                    .any(|allowed| i64::from(*allowed) == level)
            }),
            Node::OrderedList => attr("start").is_none_or(|start| {
                read::integer(start).is_some_and(|start| (1..=MAX_LIST_START).contains(&start))
            }),
            Node::CodeBlock => match attr("language") {
                None | Some(Value::Null) => true,
                Some(Value::String(language)) => valid_language(language),
                Some(_) => false,
            },
            Node::Image => attr("asset").and_then(read::identifier).is_some(),
            _ => true,
        };
        if valid {
            Ok(())
        } else {
            Err(structure(reason::INVALID_ATTR, at))
        }
    }

    /// The marks of a text node at `at`, one by one in input order: a known type, allowed by the
    /// profile, and for a `link` a link object with a target (else `invalid_attr`), of a type in
    /// the profile's link types (`validation.linkType`) whose target passes its rule of 6.10
    /// (`validation.url`, `validation.email`, `validation.phone`). Then `code` together with a
    /// mark of another type, or any mark on text inside a `codeBlock`: `invalid_marks`. A
    /// duplicate mark is not a problem (7.4 step 6 keeps the first), but it is checked like the
    /// others.
    fn marks(&self, marks: &[Value], in_code_block: bool, at: &str) -> Result<(), Violation> {
        let mut types: Vec<Mark> = Vec::new();
        for mark in marks {
            let Some(kind) = Mark::of(mark) else {
                return Err(structure(reason::UNKNOWN_MARK, at));
            };
            if !kind.allowed(self.profile) {
                return Err(structure(reason::MARK_NOT_ALLOWED, at));
            }
            if kind == Mark::Link {
                let Some(link) = mark_link(mark) else {
                    return Err(structure(reason::INVALID_ATTR, at));
                };
                if !self.profile.link_types.contains(&type_of(&link)) {
                    return Err(Violation::Rule(LINK_TYPE));
                }
                if let Some(key) = target_problem(&link) {
                    return Err(Violation::Rule(key));
                }
            }
            if !types.contains(&kind) {
                types.push(kind);
            }
        }
        let code_with_another = types.contains(&Mark::Code) && types.len() > 1;
        if code_with_another || (in_code_block && !types.is_empty()) {
            return Err(structure(reason::INVALID_MARKS, at));
        }
        Ok(())
    }

    /// The rules that ask `refs`: a `page` link mark to a leaf it knows as non-routable, an
    /// `image` whose asset it knows as not an image. A target it does not know is not a problem
    /// here (7.5).
    fn lookups(
        &self,
        node: Node,
        object: &Map<String, Value>,
        marks: &[Value],
    ) -> Result<(), Violation> {
        match node {
            Node::Text => {
                for mark in marks
                    .iter()
                    .filter(|mark| Mark::of(mark) == Some(Mark::Link))
                {
                    if let Some(Link::Page { leaf, .. }) = mark_link(mark)
                        && self.check.non_routable(leaf)
                    {
                        return Err(Violation::Rule(TARGET_TYPE));
                    }
                }
            }
            Node::Image => {
                let asset = object
                    .get("attrs")
                    .and_then(|attrs| attrs.get("asset"))
                    .and_then(read::identifier)
                    .and_then(|asset| AssetId::from_uuid(asset).ok());
                if let Some(asset) = asset
                    && self
                        .check
                        .refs
                        .asset(asset)
                        .is_some_and(|facts| facts.kind != AssetKind::Image)
                {
                    return Err(Violation::Rule(ASSET_TYPE));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The content expression of a node against its children (7.3), which have passed their own
    /// rules. An empty text node is left out: 7.4 step 7 drops it. `at` is the first child that
    /// does not fit, or the node itself when a required child is missing.
    fn content(&self, node: Node, children: &[Value], at: &str) -> Result<(), Violation> {
        let kept: Vec<(usize, Node)> = children
            .iter()
            .enumerate()
            .filter(|(_, child)| !is_empty_text(child))
            .filter_map(|(index, child)| Node::of(child).map(|node| (index, node)))
            .collect();
        let misfit =
            |index: usize| structure(reason::INVALID_CONTENT, &format!("{at}/content/{index}"));
        let missing = || structure(reason::INVALID_CONTENT, at);
        let first = |fits: &dyn Fn(Node) -> bool| {
            kept.iter()
                .find(|(_, child)| !fits(*child))
                .map(|(index, _)| *index)
        };
        let is_block = |child: Node| child.group() == Group::Block;

        let needs_one = match node.content() {
            Content::Document => {
                if let Some(index) = first(&is_block) {
                    return Err(misfit(index));
                }
                false
            }
            Content::Blocks => {
                if let Some(index) = first(&is_block) {
                    return Err(misfit(index));
                }
                true
            }
            Content::Inline => {
                if let Some(index) = first(&|child| child.group() == Group::Inline) {
                    return Err(misfit(index));
                }
                false
            }
            Content::ListItems => {
                if let Some(index) = first(&|child| child == Node::ListItem) {
                    return Err(misfit(index));
                }
                true
            }
            Content::ParagraphThenBlocks => {
                if let Some((index, child)) = kept.first()
                    && *child != Node::Paragraph
                {
                    return Err(misfit(*index));
                }
                if let Some((index, _)) = kept.iter().skip(1).find(|(_, child)| !is_block(*child)) {
                    return Err(misfit(*index));
                }
                true
            }
            Content::Texts => {
                if let Some(index) = first(&|child| child == Node::Text) {
                    return Err(misfit(index));
                }
                false
            }
            Content::Nothing => {
                if let Some((index, _)) = kept.first() {
                    return Err(misfit(*index));
                }
                false
            }
        };
        if needs_one && kept.is_empty() {
            return Err(missing());
        }
        Ok(())
    }
}

/// The array member `name` of a node: empty when it is missing, `None` when it is present and not
/// an array (`null` included).
fn array<'v>(object: &'v Map<String, Value>, name: &str) -> Option<&'v [Value]> {
    match object.get(name) {
        None => Some(&[]),
        Some(Value::Array(elements)) => Some(elements),
        Some(_) => None,
    }
}

/// A text node whose `text` is `""`, which 7.4 step 7 drops.
pub(crate) fn is_empty_text(node: &Value) -> bool {
    Node::of(node) == Some(Node::Text) && node.get("text").and_then(Value::as_str) == Some("")
}

// --- References (5.6) ----------------------------------------------------------------------------

/// The references of a rich text value in document order (5.6): the leaf of every `page` link
/// mark of a text node (`rich-text-link`) and the asset of every `image` node
/// (`rich-text-image`). Nothing is looked up.
pub(crate) fn references<F: FnMut(RefTarget, RefVia)>(node: &Value, found: &mut F) {
    match Node::of(node) {
        Some(Node::Image) => {
            if let Some(asset) = node
                .get("attrs")
                .and_then(|attrs| attrs.get("asset"))
                .and_then(read::identifier)
                .and_then(|asset| AssetId::from_uuid(asset).ok())
            {
                found(RefTarget::Asset(asset), RefVia::RichTextImage);
            }
        }
        Some(Node::Text) => {
            let marks = node.get("marks").and_then(Value::as_array);
            for mark in marks.into_iter().flatten() {
                if Mark::of(mark) == Some(Mark::Link)
                    && let Some(Link::Page { leaf, .. }) = mark_link(mark)
                {
                    found(RefTarget::Leaf(leaf), RefVia::RichTextLink);
                }
            }
        }
        _ => {}
    }
    let children = node.get("content").and_then(Value::as_array);
    for child in children.into_iter().flatten() {
        references(child, found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_node_and_mark_type_has_its_name() {
        for node in Node::ALL {
            assert_eq!(Node::from_name(node.name()), Some(node));
        }
        assert_eq!(Node::from_name("table"), None);
        assert_eq!(Node::from_name("Paragraph"), None);
        for mark in Mark::ALL {
            assert_eq!(
                Mark::of(&serde_json::json!({ "type": mark.name() })),
                Some(mark)
            );
        }
        assert_eq!(Mark::of(&serde_json::json!({ "type": "highlight" })), None);
        // The mark table is the mark order of the catalogue (TC-MODEL-10).
        let names: Vec<&str> = Mark::ALL.iter().map(|mark| mark.name()).collect();
        assert_eq!(names, crate::schema::rich_text::MARK_ORDER);
    }

    #[test]
    fn a_code_block_language_is_lowercase_letters_digits_and_hyphens() {
        for valid in ["rust", "c", "objective-c", "x86-64", &"a".repeat(32)] {
            assert!(valid_language(valid), "{valid}");
        }
        for invalid in ["", "Rust", "c++", "c#", "a b", "é", &"a".repeat(33)] {
            assert!(!valid_language(invalid), "{invalid}");
        }
    }
}
