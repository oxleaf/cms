//! Sanitizing a stored rich text value on read.
//!
//! A stored rich text value can hold content that the field's current profile no longer allows,
//! after a schema change without a content migration. Such content stays in storage until the field
//! is next written; `read`, and so every typed read, returns the value sanitized for the current
//! profile. The rules, applied bottom-up (children before their parent):
//!
//! 1. A value that is not an object with `"type": "doc"` becomes the empty document.
//! 2. A `text` node without a string `text` is dropped.
//! 3. A mark that is unknown, not allowed by the profile or has invalid attributes is removed;
//!    the text stays. A `code` mark removes the other marks of its text node.
//! 4. A `heading` whose level the profile does not allow gets the nearest allowed level (on a tie
//!    the higher number); when `heading` is off, rule 6 applies.
//! 5. An attribute with an invalid value gets its default; an `image` without a valid `asset` and
//!    an `embed` that names no video are dropped. Unknown attributes are dropped.
//! 6. A node that is unknown or not allowed by the profile is replaced: by a `paragraph` with its
//!    inline children when its children are inline nodes (a `heading` or `codeBlock` that is off;
//!    content from a `codeBlock` loses its marks), by its children when they are block nodes or
//!    `listItem`s (a `listItem` outside a list too), by nothing when it has no children.
//! 7. A child that still does not fit its parent's content expression is repaired: inline nodes
//!    directly inside a `block+` or `listItem` position are wrapped in one `paragraph`; a
//!    `listItem` whose first child is not a `paragraph` gets an empty one first; a list or
//!    `blockquote` without children is dropped.
//! 8. The canonicalization steps 2 to 8 (`canonical.rs`) are applied, and an empty `doc` gets one
//!    empty paragraph.
//!
//! The result passes every input rule of rich text for the current profile except the lookups
//! (`validation.targetType`, `validation.assetType`). Beyond the rules above, this module decides
//! the following, each so that the result passes the input rules:
//!
//! - A `heading` level that is missing or not a number counts as level 1 (the editor's default
//!   level) before rule 4 picks the nearest allowed level. A heading is allowed only when the
//!   profile has heading levels, a list only when it allows `listItem` too.
//! - A `link` mark has invalid attributes when they are not a link object with a target, when its
//!   type is outside the profile's link types, or when its target fails its rule.
//! - Characters that the string rule forbids are removed from a text.
//! - Text inside a `codeBlock` loses its marks, and a `hardBreak` there becomes the text `"\n"`
//!   (`codeBlock` holds `text*` without marks).
//! - A block node in an inline position is replaced by the inline nodes it holds; a run of nodes
//!   that are not `listItem`s inside a list is wrapped in one `listItem`; a `doc` inside a `doc`
//!   is replaced like an unknown node.
//! - A container whose content would sit more than 32 levels below `doc` (`too_deep`) is replaced
//!   by its children, innermost first: a `blockquote` by its blocks, a list by the blocks of its
//!   items. A value that passes the input rules keeps every container.
//!
//! A value that already passes the input rules (every value `apply` stores) comes back unchanged,
//! so `read` is idempotent and applying the read form changes nothing.

use serde_json::{Map, Value, json};

use super::apply::is_control_character;
use super::canonical::canonical;
use super::read;
use super::references::{stored_embed, target_problem, type_of};
use super::rich_text::{Group, MAX_DEPTH, MAX_LIST_START, Mark, Node, mark_link, valid_language};
use crate::schema::rich_text::RichTextProfile;
use crate::schema::values::RichText;

/// The heading level a heading without a numeric level counts as: the editor's default level.
const DEFAULT_HEADING_LEVEL: f64 = 1.0;

/// The rich text value sanitized for `profile`, in canonical form with its mark sets sorted by
/// `mark_order`. Total for any JSON value.
pub(crate) fn sanitize<S: AsRef<str>>(
    value: &Value,
    profile: &RichTextProfile,
    mark_order: &[S],
) -> Value {
    // Rule 1.
    let Some(document) = value
        .as_object()
        .filter(|_| Node::of(value) == Some(Node::Doc))
    else {
        return RichText::empty().as_value().clone();
    };
    let sanitizer = Sanitizer { profile };
    let content = sanitizer.fit(sanitizer.children(document), Position::Blocks);
    let content = within_depth(content);
    // Rule 8; an empty `doc` gets one empty paragraph there.
    canonical(&json!({ "type": "doc", "content": content }), mark_order)
}

/// Where a list of nodes goes: the content expression of the node that holds them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Position {
    /// `block+` of `doc` and `blockquote`, and the content of a `listItem` (`paragraph block*`;
    /// its leading paragraph is repaired where the item is placed in a list).
    Blocks,
    /// `listItem+` of `bulletList` and `orderedList`.
    ListItems,
    /// `inline*` of `paragraph` and `heading`.
    Inline,
    /// `text*` without marks, of `codeBlock`.
    Texts,
}

struct Sanitizer<'p> {
    profile: &'p RichTextProfile,
}

impl Sanitizer<'_> {
    /// Whether the profile allows the node type here: `doc`, `paragraph` and `text` always (a
    /// `doc` only as the root), a `heading` when the profile has heading levels, a list when the
    /// profile allows `listItem` too, every other node type when the profile lists it.
    fn allowed(&self, node: Node) -> bool {
        node.allowed(self.profile)
            && match node {
                Node::Doc => false,
                Node::Heading => !self.profile.heading_levels.is_empty(),
                Node::BulletList | Node::OrderedList => Node::ListItem.allowed(self.profile),
                _ => true,
            }
    }

    /// The children of a stored node, each sanitized and replaced by what replaces it, in order;
    /// not yet fitted to the node's content expression. `content` that is not an array holds no
    /// children.
    fn children(&self, object: &Map<String, Value>) -> Vec<Value> {
        object
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .flat_map(|child| self.node(child))
            .collect()
    }

    /// What a stored node becomes: itself sanitized, what replaces it (rule 6), or nothing. A
    /// value that is not an object is not a node and has no children: nothing.
    fn node(&self, value: &Value) -> Vec<Value> {
        let Some(object) = value.as_object() else {
            return Vec::new();
        };
        match Node::of(value) {
            Some(node) if self.allowed(node) => self.allowed_node(node, object),
            // A node with inline content that is off: a paragraph with its inline children.
            Some(node @ (Node::Heading | Node::CodeBlock)) => {
                let position = if node == Node::CodeBlock {
                    Position::Texts
                } else {
                    Position::Inline
                };
                let inline = self.fit(self.children(object), position);
                if inline.is_empty() {
                    Vec::new()
                } else {
                    vec![element(Node::Paragraph, None, inline)]
                }
            }
            _ => self.replaced(object),
        }
    }

    /// Rule 6 for a node that is unknown or not allowed (other than a heading or code block): a
    /// paragraph with its children when they are all inline, else its children (the parent fits
    /// them to its content expression), nothing when it has none.
    fn replaced(&self, object: &Map<String, Value>) -> Vec<Value> {
        let children = self.children(object);
        if !children.is_empty() && children.iter().all(is_inline) {
            vec![element(Node::Paragraph, None, children)]
        } else {
            children
        }
    }

    /// A node the profile allows, with its attributes (rules 4 and 5) and its children fitted to
    /// its content expression (rule 7). A list or blockquote without children, an image without a
    /// valid asset, and an embed without a video, is nothing.
    fn allowed_node(&self, node: Node, object: &Map<String, Value>) -> Vec<Value> {
        let attrs = object.get("attrs").and_then(Value::as_object);
        let attr = |name: &str| attrs.and_then(|attrs| attrs.get(name));
        let sanitized = match node {
            Node::Text => return self.text(object),
            Node::Doc => return self.replaced(object),
            Node::Paragraph => element(
                node,
                None,
                self.fit(self.children(object), Position::Inline),
            ),
            Node::Heading => element(
                node,
                Some(json!({ "level": self.heading_level(attr("level")) })),
                self.fit(self.children(object), Position::Inline),
            ),
            Node::CodeBlock => {
                let language = match attr("language") {
                    Some(Value::String(language)) if valid_language(language) => {
                        Value::from(language.as_str())
                    }
                    _ => Value::Null,
                };
                element(
                    node,
                    Some(json!({ "language": language })),
                    self.fit(self.children(object), Position::Texts),
                )
            }
            Node::Blockquote | Node::BulletList | Node::OrderedList => {
                let position = if node == Node::Blockquote {
                    Position::Blocks
                } else {
                    Position::ListItems
                };
                let content = self.fit(self.children(object), position);
                if content.is_empty() {
                    return Vec::new();
                }
                let attrs = (node == Node::OrderedList)
                    .then(|| json!({ "start": list_start(attr("start")) }));
                element(node, attrs, content)
            }
            Node::ListItem => element(
                node,
                None,
                self.fit(self.children(object), Position::Blocks),
            ),
            Node::Image => match attr("asset").and_then(read::identifier) {
                Some(asset) => element(
                    node,
                    Some(json!({ "asset": read::identifier_value(&asset) })),
                    Vec::new(),
                ),
                None => return Vec::new(),
            },
            Node::Embed => match object.get("attrs").and_then(stored_embed) {
                Some(embed) => element(node, Some(embed.write()), Vec::new()),
                None => return Vec::new(),
            },
            // Their children, if any, are dropped: they take no content.
            Node::HorizontalRule | Node::HardBreak => element(node, None, Vec::new()),
        };
        vec![sanitized]
    }

    /// A text node (rules 2 and 3): dropped without a string `text`; the characters the string rule
    /// forbids removed (dropped when nothing is left); only the marks that the profile allows with
    /// valid attributes kept, and of those only `code` when it is there.
    fn text(&self, object: &Map<String, Value>) -> Vec<Value> {
        let Some(Value::String(text)) = object.get("text") else {
            return Vec::new();
        };
        let text: String = text.chars().filter(|c| !is_control_character(*c)).collect();
        if text.is_empty() {
            return Vec::new();
        }
        let mut marks: Vec<&Value> = object
            .get("marks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|mark| self.mark_allowed(mark))
            .collect();
        if marks.iter().any(|mark| Mark::of(mark) == Some(Mark::Code)) {
            marks.retain(|mark| Mark::of(mark) == Some(Mark::Code));
        }
        let mut node = Map::new();
        node.insert("type".to_owned(), Value::from(Node::Text.name()));
        if !marks.is_empty() {
            node.insert(
                "marks".to_owned(),
                Value::Array(marks.into_iter().cloned().collect()),
            );
        }
        node.insert("text".to_owned(), Value::from(text));
        vec![Value::Object(node)]
    }

    /// A mark of a type the profile allows; a `link` whose attributes are a link object with a
    /// target, of a type in the profile's link types, whose target passes its rule.
    fn mark_allowed(&self, mark: &Value) -> bool {
        match Mark::of(mark) {
            Some(Mark::Link) if Mark::Link.allowed(self.profile) => {
                mark_link(mark).is_some_and(|link| {
                    self.profile.link_types.contains(&type_of(&link))
                        && target_problem(&link).is_none()
                })
            }
            Some(Mark::Link) | None => false,
            Some(kind) => kind.allowed(self.profile),
        }
    }

    /// Rule 4: the allowed level nearest to the stored one, on a tie the higher. A level that is
    /// missing or not a number counts as level 1.
    fn heading_level(&self, level: Option<&Value>) -> u8 {
        let wanted = level
            .and_then(Value::as_f64)
            .unwrap_or(DEFAULT_HEADING_LEVEL);
        let distance = |level: u8| (f64::from(level) - wanted).abs();
        self.profile
            .heading_levels
            .iter()
            .copied()
            .min_by(|a, b| distance(*a).total_cmp(&distance(*b)).then(b.cmp(a)))
            // `allowed` lets a heading through only with heading levels.
            .unwrap_or(1)
    }

    /// Rule 7: sanitized nodes fitted to the content expression of the node that holds them.
    fn fit(&self, nodes: Vec<Value>, position: Position) -> Vec<Value> {
        match position {
            Position::Inline => nodes.into_iter().flat_map(inline_content).collect(),
            Position::Texts => nodes
                .into_iter()
                .flat_map(inline_content)
                .map(plain_text_node)
                .collect(),
            Position::Blocks => {
                let mut blocks = Vec::new();
                let mut run = Vec::new();
                for node in nodes {
                    match Node::of(&node) {
                        Some(Node::ListItem) => {
                            wrap_run(&mut run, &mut blocks);
                            blocks.extend(content_of(node));
                        }
                        _ if is_inline(&node) => run.push(node),
                        _ => {
                            wrap_run(&mut run, &mut blocks);
                            blocks.push(node);
                        }
                    }
                }
                wrap_run(&mut run, &mut blocks);
                blocks
            }
            Position::ListItems => {
                let mut items = Vec::new();
                let mut run = Vec::new();
                for node in nodes {
                    if Node::of(&node) == Some(Node::ListItem) {
                        self.wrap_items(&mut run, &mut items);
                        items.push(leading_paragraph(node));
                    } else {
                        run.push(node);
                    }
                }
                self.wrap_items(&mut run, &mut items);
                items
            }
        }
    }

    /// A run of nodes that are not list items inside a list: one list item holding them.
    fn wrap_items(&self, run: &mut Vec<Value>, items: &mut Vec<Value>) {
        if !run.is_empty() {
            let content = self.fit(std::mem::take(run), Position::Blocks);
            items.push(leading_paragraph(element(Node::ListItem, None, content)));
        }
    }
}

/// A node with these attributes and children; `content` only when there are children.
fn element(node: Node, attrs: Option<Value>, content: Vec<Value>) -> Value {
    let mut element = Map::new();
    element.insert("type".to_owned(), Value::from(node.name()));
    if let Some(attrs) = attrs {
        element.insert("attrs".to_owned(), attrs);
    }
    if !content.is_empty() {
        element.insert("content".to_owned(), Value::Array(content));
    }
    Value::Object(element)
}

/// A sanitized inline node: `text` or `hardBreak`.
fn is_inline(node: &Value) -> bool {
    Node::of(node).is_some_and(|node| node.group() == Group::Inline)
}

/// The children of a sanitized node, taken out of it.
fn content_of(node: Value) -> Vec<Value> {
    match node {
        Value::Object(mut object) => match object.remove("content") {
            Some(Value::Array(content)) => content,
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The children of a sanitized node.
fn children_of(node: &Value) -> &[Value] {
    node.get("content")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// A sanitized node in an inline position: itself when it is inline, else the inline nodes it
/// holds at any depth, in document order.
fn inline_content(node: Value) -> Vec<Value> {
    if is_inline(&node) {
        vec![node]
    } else {
        content_of(node)
            .into_iter()
            .flat_map(inline_content)
            .collect()
    }
}

/// An inline node in a `codeBlock`: a text without its marks; a hard break as the text `"\n"`.
fn plain_text_node(node: Value) -> Value {
    if Node::of(&node) == Some(Node::Text)
        && let Value::Object(mut object) = node
    {
        object.remove("marks");
        return Value::Object(object);
    }
    json!({ "type": Node::Text.name(), "text": "\n" })
}

/// Moves a run of inline nodes into `blocks` as one paragraph.
fn wrap_run(run: &mut Vec<Value>, blocks: &mut Vec<Value>) {
    if !run.is_empty() {
        blocks.push(element(Node::Paragraph, None, std::mem::take(run)));
    }
}

/// A list item whose first child is a paragraph: an empty paragraph goes first when it is not.
fn leading_paragraph(item: Value) -> Value {
    let mut content = content_of(item);
    if content.first().and_then(Node::of) != Some(Node::Paragraph) {
        content.insert(0, element(Node::Paragraph, None, Vec::new()));
    }
    element(Node::ListItem, None, content)
}

/// `start` of an `orderedList`: an integer from 1 to 99,999, else its default 1 (rule 5).
fn list_start(start: Option<&Value>) -> i64 {
    start
        .and_then(read::integer)
        .filter(|start| (1..=MAX_LIST_START).contains(start))
        .unwrap_or(1)
}

/// The fitted children of `doc` with every container that sits too deep replaced by its children,
/// innermost first, so that no node is more than 32 levels below `doc`. Content within the limit is
/// returned as it is.
fn within_depth(content: Vec<Value>) -> Vec<Value> {
    // The children of `doc` are at level 1, so the deepest node of a child is at level
    // `1 + height`.
    if content.iter().all(|node| height(node) < MAX_DEPTH) {
        return content;
    }
    content
        .into_iter()
        .flat_map(|node| place(node, 1))
        .collect()
}

/// The number of levels below a node.
fn height(node: &Value) -> usize {
    children_of(node)
        .iter()
        .map(|child| 1 + height(child))
        .max()
        .unwrap_or(0)
}

/// The levels a node needs below the place of its deepest text block once every container in
/// it is replaced by its children: 1 when it holds a `paragraph`, `heading` or `codeBlock` with
/// children, else 0.
fn needs(node: &Value) -> usize {
    match Node::of(node) {
        Some(Node::Paragraph | Node::Heading | Node::CodeBlock) => {
            usize::from(!children_of(node).is_empty())
        }
        _ => children_of(node).iter().map(needs).max().unwrap_or(0),
    }
}

/// A fitted block node placed at `level`: a `blockquote` is kept when its content fits below
/// it (its children at `level + 1`), a list when the content of its items fits (at
/// `level + 2`); otherwise it is replaced by its blocks, or by the blocks of its items, at
/// `level`. Both keep the parent's content expression: they are blocks, and never the first
/// child of a list item. The caller has made sure that `level + needs(node)` is within the limit.
fn place(node: Value, level: usize) -> Vec<Value> {
    match Node::of(&node) {
        Some(Node::Blockquote) => {
            let keep = level + 1 + needs(&node) <= MAX_DEPTH;
            let (shell, children) = split(node);
            if keep {
                vec![join(
                    shell,
                    children
                        .into_iter()
                        .flat_map(|child| place(child, level + 1))
                        .collect(),
                )]
            } else {
                children
                    .into_iter()
                    .flat_map(|child| place(child, level))
                    .collect()
            }
        }
        Some(Node::BulletList | Node::OrderedList) => {
            let keep = level + 2 + needs(&node) <= MAX_DEPTH;
            let (shell, items) = split(node);
            if keep {
                let items = items
                    .into_iter()
                    .map(|item| {
                        let (item, blocks) = split(item);
                        join(
                            item,
                            blocks
                                .into_iter()
                                .flat_map(|block| place(block, level + 2))
                                .collect(),
                        )
                    })
                    .collect();
                vec![join(shell, items)]
            } else {
                items
                    .into_iter()
                    .flat_map(content_of)
                    .flat_map(|block| place(block, level))
                    .collect()
            }
        }
        _ => vec![node],
    }
}

/// A node without its children, and its children.
fn split(node: Value) -> (Value, Vec<Value>) {
    match node {
        Value::Object(mut object) => {
            let content = match object.remove("content") {
                Some(Value::Array(content)) => content,
                _ => Vec::new(),
            };
            (Value::Object(object), content)
        }
        other => (other, Vec::new()),
    }
}

/// A node from [`split`] with these children.
fn join(node: Value, content: Vec<Value>) -> Value {
    match node {
        Value::Object(mut object) => {
            if !content.is_empty() {
                object.insert("content".to_owned(), Value::Array(content));
            }
            Value::Object(object)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::schema::LinkType;
    use crate::schema::rich_text::MARK_ORDER;

    fn profile(allow: &[&str], deny: &[&str], headings: Option<&[u8]>) -> RichTextProfile {
        RichTextProfile::from_features(allow, deny, headings, None)
    }

    fn basic() -> RichTextProfile {
        RichTextProfile::default()
    }

    fn full() -> RichTextProfile {
        profile(
            &[
                "underline",
                "strike",
                "code",
                "code_block",
                "horizontal_rule",
                "image",
            ],
            &[],
            Some(&[1, 2, 3, 4, 5, 6]),
        )
    }

    fn bare() -> RichTextProfile {
        profile(
            &[],
            &[
                "bold",
                "italic",
                "link",
                "heading",
                "bullet_list",
                "ordered_list",
                "blockquote",
                "hard_break",
            ],
            None,
        )
    }

    fn sanitized(value: &Value, profile: &RichTextProfile) -> Value {
        sanitize(value, profile, &MARK_ORDER)
    }

    fn doc(children: Value) -> Value {
        json!({ "type": "doc", "content": children })
    }

    fn p(children: Value) -> Value {
        json!({ "type": "paragraph", "content": children })
    }

    fn t(text: &str) -> Value {
        json!({ "type": "text", "text": text })
    }

    fn marked(text: &str, marks: Value) -> Value {
        json!({ "type": "text", "text": text, "marks": marks })
    }

    fn heading(level: Value, text: &str) -> Value {
        json!({ "type": "heading", "attrs": { "level": level }, "content": [t(text)] })
    }

    fn item(children: Value) -> Value {
        json!({ "type": "listItem", "content": children })
    }

    fn empty() -> Value {
        json!({ "type": "doc", "content": [ { "type": "paragraph" } ] })
    }

    #[test]
    fn a_value_that_is_not_a_doc_is_the_empty_document() {
        for value in [
            json!(null),
            json!("<p>Hello</p>"),
            json!([]),
            json!({ "type": "paragraph", "content": [t("a")] }),
            json!({ "content": [p(json!([t("a")]))] }),
            json!({ "type": "doc" }),
            json!({ "type": "doc", "content": "x" }),
            json!({ "type": "doc", "content": [ 5, null, t("") ] }),
        ] {
            assert_eq!(sanitized(&value, &basic()), empty(), "{value}");
        }
    }

    #[test]
    fn a_heading_gets_the_nearest_allowed_level_and_the_higher_on_a_tie() {
        let two_four = profile(&[], &[], Some(&[2, 4]));
        for (level, expected) in [
            (json!(1), 2),
            (json!(2), 2),
            (json!(3), 4),
            (json!(4), 4),
            (json!(6), 4),
            (json!(2.0), 2),
            (json!(2.9), 2),
            (json!(-7), 2),
            (json!(99), 4),
            (json!("3"), 2),
            (json!(null), 2),
        ] {
            assert_eq!(
                sanitized(&doc(json!([heading(level.clone(), "H")])), &two_four),
                doc(json!([heading(json!(expected), "H")])),
                "level {level}"
            );
        }
        // A heading without `attrs`, or with `attrs` that are not an object, counts as level 1.
        let one_three = profile(&[], &[], Some(&[3, 5]));
        for node in [
            json!({ "type": "heading", "content": [t("H")] }),
            json!({ "type": "heading", "attrs": 4, "content": [t("H")] }),
        ] {
            assert_eq!(
                sanitized(&doc(json!([node])), &one_three),
                doc(json!([heading(json!(3), "H")]))
            );
        }
        // Off: a paragraph with its inline content; an empty heading leaves nothing.
        assert_eq!(
            sanitized(
                &doc(json!([heading(json!(2), "H"), heading(json!(2), "")])),
                &bare()
            ),
            doc(json!([p(json!([t("H")]))]))
        );
    }

    #[test]
    fn marks_the_profile_does_not_allow_or_with_invalid_attributes_are_removed() {
        let link = |attrs: Value| json!({ "type": "link", "attrs": attrs });
        let value = doc(json!([p(json!([
            marked(
                "a",
                json!([ { "type": "underline" }, { "type": "bold", "attrs": { "x": 1 } }, { "type": "highlight" }, "bold", null ])
            ),
            marked(
                "b",
                json!([link(json!({ "type": "url", "url": "javascript:alert(1)" })), { "type": "italic" }])
            ),
            marked("c", json!([link(json!({ "href": "https://example.com" }))])),
            marked(
                "d",
                json!([link(json!({ "type": "url", "url": "https://example.com" }))])
            ),
            marked(
                "e",
                json!([link(json!({ "type": "phone", "phone": "12" }))])
            ),
            marked("f", json!("bold")),
        ]))]));

        assert_eq!(
            sanitized(&value, &basic()),
            doc(json!([p(json!([
                marked("a", json!([ { "type": "bold" } ])),
                marked("b", json!([ { "type": "italic" } ])),
                t("c"),
                marked(
                    "d",
                    json!([link(
                        json!({ "type": "url", "url": "https://example.com", "new_tab": false })
                    )])
                ),
                t("ef"),
            ]))]))
        );

        // A link type outside the profile's link types is not allowed.
        let mail_only = RichTextProfile::from_features(&[], &[], None, Some(&[LinkType::Email]));
        let value = doc(json!([p(json!([
            marked(
                "a",
                json!([link(json!({ "type": "url", "url": "https://example.com" }))])
            ),
            marked(
                "b",
                json!([link(json!({ "type": "email", "email": "ada@oxleaf.test" }))])
            ),
        ]))]));
        assert_eq!(
            sanitized(&value, &mail_only),
            doc(json!([p(json!([
                t("a"),
                marked(
                    "b",
                    json!([link(json!({ "type": "email", "email": "ada@oxleaf.test" }))])
                ),
            ]))]))
        );
    }

    #[test]
    fn a_code_mark_removes_the_other_marks_of_its_text_node() {
        let value = doc(json!([p(json!([marked(
            "a",
            json!([ { "type": "bold" }, { "type": "code" }, { "type": "italic" } ])
        ),]))]));

        assert_eq!(
            sanitized(&value, &full()),
            doc(json!([p(json!([marked(
                "a",
                json!([ { "type": "code" } ])
            )]))]))
        );
        // Where `code` is off, it is removed and removes nothing.
        assert_eq!(
            sanitized(&value, &basic()),
            doc(json!([p(json!([marked(
                "a",
                json!([ { "type": "bold" }, { "type": "italic" } ])
            )]))]))
        );
    }

    #[test]
    fn invalid_attributes_get_their_default_and_an_image_without_an_asset_is_dropped() {
        let asset = "3C0E7F6A-1B2D-4C3E-9F4A-5B6C7D8E9F01";
        let value = doc(json!([
            { "type": "orderedList", "attrs": { "start": 0 }, "content": [item(json!([p(json!([t("a")]))]))] },
            { "type": "orderedList", "attrs": { "start": null, "type": "a" }, "content": [item(json!([p(json!([t("b")]))]))] },
            { "type": "orderedList", "attrs": { "start": 7.0 }, "content": [item(json!([p(json!([t("c")]))]))] },
            { "type": "codeBlock", "attrs": { "language": "C++" }, "content": [t("x")] },
            { "type": "codeBlock", "attrs": { "language": "rust" }, "content": [t("y")] },
            { "type": "image", "attrs": { "asset": "not-a-uuid" } },
            { "type": "image" },
            { "type": "image", "attrs": { "asset": asset, "alt": "x" } },
        ]));

        let list = |start: i64, text: &str| json!({ "type": "orderedList", "attrs": { "start": start }, "content": [item(json!([p(json!([t(text)]))]))] });
        assert_eq!(
            sanitized(&value, &full()),
            doc(json!([
                list(1, "a"),
                list(1, "b"),
                list(7, "c"),
                { "type": "codeBlock", "attrs": { "language": null }, "content": [t("x")] },
                { "type": "codeBlock", "attrs": { "language": "rust" }, "content": [t("y")] },
                { "type": "image", "attrs": { "asset": asset.to_lowercase() } },
            ]))
        );
    }

    #[test]
    fn a_node_that_is_off_or_unknown_is_replaced_by_a_paragraph_its_children_or_nothing() {
        let value = doc(json!([
            { "type": "codeBlock", "content": [marked("x = 1", json!([ { "type": "bold" } ])), { "type": "hardBreak" }, t("y")] },
            { "type": "blockquote", "content": [p(json!([t("q")]))] },
            { "type": "bulletList", "content": [item(json!([p(json!([t("i")])), { "type": "blockquote", "content": [p(json!([t("j")]))] }]))] },
            { "type": "callout", "content": [t("c"), { "type": "mention", "attrs": { "id": 1 } }] },
            { "type": "table", "content": [ { "type": "tableRow", "content": [ { "type": "tableCell", "content": [p(json!([t("cell")]))] } ] } ] },
            { "type": "image", "attrs": { "asset": "3c0e7f6a-1b2d-4c3e-9f4a-5b6c7d8e9f01" } },
            { "type": "horizontalRule" },
            p(json!([t("a"), { "type": "hardBreak" }, t("b")])),
            { "type": "doc", "content": [p(json!([t("d")]))] },
            item(json!([p(json!([t("k")]))])),
        ]));

        // Bottom-up: the hard break, which is off too, is gone before its code block becomes a
        // paragraph.
        assert_eq!(
            sanitized(&value, &bare()),
            doc(json!([
                p(json!([t("x = 1y")])),
                p(json!([t("q")])),
                p(json!([t("i")])),
                p(json!([t("j")])),
                p(json!([t("c")])),
                p(json!([t("cell")])),
                p(json!([t("ab")])),
                p(json!([t("d")])),
                p(json!([t("k")])),
            ]))
        );
    }

    #[test]
    fn a_list_item_outside_a_list_is_replaced_by_its_children() {
        let value = doc(json!([
            item(json!([p(json!([t("a")])), { "type": "blockquote", "content": [p(json!([t("b")]))] }])),
            { "type": "blockquote", "content": [item(json!([p(json!([t("c")]))]))] },
        ]));

        assert_eq!(
            sanitized(&value, &basic()),
            doc(json!([
                p(json!([t("a")])),
                { "type": "blockquote", "content": [p(json!([t("b")]))] },
                { "type": "blockquote", "content": [p(json!([t("c")]))] },
            ]))
        );
    }

    #[test]
    fn children_that_do_not_fit_are_repaired() {
        let value = doc(json!([
            t("a"),
            { "type": "hardBreak" },
            marked("b", json!([ { "type": "bold" } ])),
            p(json!([t("c")])),
            t("d"),
            { "type": "blockquote" },
            { "type": "blockquote", "content": [t("e")] },
            { "type": "bulletList", "content": [] },
            { "type": "bulletList", "content": [
                item(json!([{ "type": "blockquote", "content": [p(json!([t("f")]))] }])),
                item(json!([])),
                p(json!([t("g")])),
                t("h"),
                item(json!([t("i"), p(json!([t("j")]))])),
            ] },
            p(json!([p(json!([t("k")])), { "type": "bulletList", "content": [item(json!([p(json!([t("l")]))]))] }])),
        ]));

        assert_eq!(
            sanitized(&value, &basic()),
            doc(json!([
                p(json!([t("a"), { "type": "hardBreak" }, marked("b", json!([ { "type": "bold" } ]))])),
                p(json!([t("c")])),
                p(json!([t("d")])),
                { "type": "blockquote", "content": [p(json!([t("e")]))] },
                { "type": "bulletList", "content": [
                    item(json!([ { "type": "paragraph" }, { "type": "blockquote", "content": [p(json!([t("f")]))] } ])),
                    item(json!([ { "type": "paragraph" } ])),
                    item(json!([p(json!([t("g")])), p(json!([t("h")]))])),
                    item(json!([p(json!([t("i")])), p(json!([t("j")]))])),
                ] },
                p(json!([t("kl")])),
            ]))
        );
    }

    #[test]
    fn text_without_a_string_is_dropped_and_forbidden_characters_are_removed() {
        let value = doc(json!([p(json!([
            { "type": "text" },
            { "type": "text", "text": 5 },
            t("a\u{0}b\u{7F}"),
            t("\u{1}"),
            t("\tc\r\n"),
        ]))]));

        assert_eq!(
            sanitized(&value, &basic()),
            doc(json!([p(json!([t("ab\tc\n")]))]))
        );
    }

    #[test]
    fn text_in_a_code_block_has_no_marks_and_a_hard_break_there_is_a_line_feed() {
        let value = doc(json!([
            { "type": "codeBlock", "content": [
                marked("a", json!([ { "type": "code" } ])),
                { "type": "hardBreak" },
                p(json!([marked("b", json!([ { "type": "bold" } ]))])),
            ] },
        ]));

        assert_eq!(
            sanitized(&value, &full()),
            doc(json!([
                { "type": "codeBlock", "attrs": { "language": null }, "content": [t("a\nb")] }
            ]))
        );
    }

    #[test]
    fn a_container_too_deep_below_doc_is_replaced_by_its_children_innermost_first() {
        /// `n` nested blockquotes, the innermost holding `content`.
        fn quotes(n: usize, content: Value) -> Value {
            (1..n).fold(
                json!({ "type": "blockquote", "content": content }),
                |node, _| json!({ "type": "blockquote", "content": [node] }),
            )
        }
        let text = p(json!([t("a")]));

        // 30 quotes: the text is at level 32. Unchanged.
        let fits = doc(json!([quotes(30, json!([text.clone()]))]));
        assert_eq!(sanitized(&fits, &basic()), fits);
        // 31 quotes put the text at level 33: the innermost quote goes, and so do deeper ones.
        for n in [31, 40] {
            assert_eq!(
                sanitized(&doc(json!([quotes(n, json!([text.clone()]))])), &basic()),
                fits,
                "{n} quotes"
            );
        }
        // A quote at level 31 that holds only an image is within the limit and stays.
        let image = json!({ "type": "image", "attrs": { "asset": "3c0e7f6a-1b2d-4c3e-9f4a-5b6c7d8e9f01" } });
        let image_quotes = doc(json!([quotes(31, json!([image]))]));
        assert_eq!(sanitized(&image_quotes, &full()), image_quotes);

        // A list at level 30 would put its text at level 33: the blocks of its items replace it.
        // What is not too deep stays as it is.
        let b = p(json!([t("b")]));
        let list = json!({ "type": "bulletList", "content": [item(json!([text.clone()])), item(json!([b.clone()]))] });
        assert_eq!(
            sanitized(
                &doc(json!([text.clone(), quotes(29, json!([list.clone()]))])),
                &basic()
            ),
            doc(json!([text.clone(), quotes(29, json!([text.clone(), b]))]))
        );
        let shallow = doc(json!([text, quotes(28, json!([list]))]));
        assert_eq!(sanitized(&shallow, &basic()), shallow);
    }

    #[test]
    fn a_value_that_passes_7_5_comes_back_unchanged() {
        let value = doc(json!([
            heading(json!(2), "Title"),
            p(json!([
                t("a "),
                marked("b", json!([
                    { "type": "link", "attrs": { "type": "page", "leaf": "9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10" } },
                    { "type": "bold" }
                ])),
                { "type": "hardBreak" },
                t("c\n")
            ])),
            { "type": "orderedList", "attrs": { "start": 3 }, "content": [
                item(json!([p(json!([t("x")])), { "type": "blockquote", "content": [ { "type": "paragraph" } ] }]))
            ] },
            { "type": "bulletList", "content": [item(json!([ { "type": "paragraph" } ]))] },
            { "type": "codeBlock", "attrs": { "language": "rust" }, "content": [t("fn main() {}\n")] },
            { "type": "horizontalRule" },
            { "type": "image", "attrs": { "asset": "3c0e7f6a-1b2d-4c3e-9f4a-5b6c7d8e9f01" } },
            { "type": "heading", "attrs": { "level": 6 } },
            { "type": "paragraph" }
        ]));

        assert_eq!(sanitized(&value, &full()), value);
        let once = sanitized(&value, &basic());
        assert_eq!(sanitized(&once, &basic()), once);
        assert_eq!(sanitized(&empty(), &bare()), empty());
    }
}
