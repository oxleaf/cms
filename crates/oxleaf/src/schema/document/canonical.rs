//! The canonical form of a rich text value.
//!
//! `apply` stores a valid input document in this form; sanitizing on read ends with the same steps.
//! None of the steps is a problem:
//!
//! 1. `null`, and a `doc` without content, become the empty document.
//! 2. A node keeps only `type`, `attrs`, `content`, `marks` and `text`; a mark keeps only `type`
//!    and `attrs`. Only a text node keeps `text`.
//! 3. `attrs` is present exactly when the node or mark type has attributes, and holds exactly
//!    those: a missing attribute with a default gets it (`orderedList.start` 1,
//!    `codeBlock.language` `null`), other attributes are dropped. A `link` mark's attributes are
//!    normalized as a link without `text`, those of an `embed` node as the value of an embed field.
//! 4. `content` and `marks` are present exactly when they are not empty.
//! 5. Marks on a node that is not `text` are dropped.
//! 6. A mark set is sorted by the catalogue's `mark_order`; of two marks of the same type the
//!    first is kept.
//! 7. A text node whose `text` is `""` is dropped; adjacent text nodes with equal mark sets are
//!    merged.
//! 8. In a text node, `\r\n` and a lone `\r` become `\n`. Nothing else in the text changes: no
//!    trimming, no collapsing of spaces.
//!
//! Canonicalization is idempotent: a canonical document comes back unchanged.

use serde_json::{Map, Value};

use super::read;
use super::references::embed_value;
use super::rich_text::{Mark, Node, mark_link};
use crate::schema::values::RichText;

/// The canonical form of a rich text value that passed the input rules (or was sanitized). Total
/// for any JSON value: what it does not understand (an element that is not a node, an unknown type)
/// it drops or keeps by its `type` alone.
pub(crate) fn canonical<S: AsRef<str>>(value: &Value, mark_order: &[S]) -> Value {
    let Some(mut document) = node(value, mark_order) else {
        return RichText::empty().as_value().clone();
    };
    // Step 1, also for a `doc` whose content step 7 emptied.
    if !document.contains_key("content") {
        document.insert(
            "content".to_owned(),
            Value::Array(vec![serde_json::json!({ "type": "paragraph" })]),
        );
    }
    Value::Object(document)
}

/// The canonical form of one node; `None` when the node is dropped (an empty text node, or a
/// value that is not a node).
fn node<S: AsRef<str>>(value: &Value, mark_order: &[S]) -> Option<Map<String, Value>> {
    let object = value.as_object()?;
    let name = object.get("type")?.as_str()?;
    let kind = Node::from_name(name);
    let mut node = Map::new();
    node.insert("type".to_owned(), Value::from(name));
    if let Some(attrs) = kind.and_then(|kind| attributes(kind, object.get("attrs"))) {
        node.insert("attrs".to_owned(), attrs);
    }
    if kind == Some(Node::Text) {
        let text = line_feeds(
            object
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        );
        if text.is_empty() {
            return None;
        }
        let marks = mark_set(object.get("marks"), mark_order);
        if !marks.is_empty() {
            node.insert("marks".to_owned(), Value::Array(marks));
        }
        node.insert("text".to_owned(), Value::from(text));
    } else {
        let content = content(object.get("content"), mark_order);
        if !content.is_empty() {
            node.insert("content".to_owned(), Value::Array(content));
        }
    }
    Some(node)
}

/// The canonical children of a node: each canonical, empty text nodes dropped, and adjacent text
/// nodes with equal mark sets merged into one.
fn content<S: AsRef<str>>(children: Option<&Value>, mark_order: &[S]) -> Vec<Value> {
    let mut content: Vec<Map<String, Value>> = Vec::new();
    for child in children.and_then(Value::as_array).into_iter().flatten() {
        let Some(child) = node(child, mark_order) else {
            continue;
        };
        if let Some(previous) = content.last_mut()
            && is_text(previous)
            && is_text(&child)
            && previous.get("marks") == child.get("marks")
        {
            let joined = format!("{}{}", text_of(previous), text_of(&child));
            previous.insert("text".to_owned(), Value::from(joined));
        } else {
            content.push(child);
        }
    }
    content.into_iter().map(Value::Object).collect()
}

fn is_text(node: &Map<String, Value>) -> bool {
    node.get("type").and_then(Value::as_str) == Some(Node::Text.name())
}

fn text_of(node: &Map<String, Value>) -> &str {
    node.get("text").and_then(Value::as_str).unwrap_or_default()
}

/// The attributes of a node type that has any, exactly those, with their defaults; `None` for a
/// node type without attributes.
fn attributes(node: Node, attrs: Option<&Value>) -> Option<Value> {
    if node == Node::Embed {
        let embed = attrs
            .and_then(Value::as_object)
            .and_then(|attrs| embed_value(attrs).ok());
        return Some(match embed {
            Some(embed) => embed.write(),
            None => attrs.cloned().unwrap_or(Value::Null),
        });
    }
    let attr = |name: &str| attrs.and_then(|attrs| attrs.get(name));
    let (name, value) = match node {
        Node::Heading => ("level", whole(attr("level"))),
        Node::OrderedList => (
            "start",
            attr("start").map_or_else(|| Value::from(1), |start| whole(Some(start))),
        ),
        Node::CodeBlock => ("language", attr("language").cloned().unwrap_or(Value::Null)),
        Node::Image => (
            "asset",
            match attr("asset") {
                Some(asset) => read::identifier(asset)
                    .map_or_else(|| asset.clone(), |id| read::identifier_value(&id)),
                None => Value::Null,
            },
        ),
        _ => return None,
    };
    let mut attrs = Map::new();
    attrs.insert(name.to_owned(), value);
    Some(Value::Object(attrs))
}

/// An integer attribute as a JSON integer (`2.0` becomes `2`); a value that is not one stays as
/// it is.
fn whole(value: Option<&Value>) -> Value {
    match value {
        Some(value) => read::integer(value).map_or_else(|| value.clone(), Value::from),
        None => Value::Null,
    }
}

/// The canonical mark set of a text node: each mark with `type` and, for a `link`, its link
/// object without `text`; sorted by `mark_order` (a type it does not list goes last); the first
/// mark of each type kept.
fn mark_set<S: AsRef<str>>(marks: Option<&Value>, mark_order: &[S]) -> Vec<Value> {
    let rank = |name: &str| {
        mark_order
            .iter()
            .position(|ordered| ordered.as_ref() == name)
            .unwrap_or(usize::MAX)
    };
    let mut set: Vec<(usize, &str, Value)> = marks
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|mark| {
            let name = mark.get("type")?.as_str()?;
            Some((rank(name), name, canonical_mark(name, mark)))
        })
        .collect();
    // A stable sort keeps the input order of marks of the same type, so the first is kept.
    set.sort_by_key(|(rank, _, _)| *rank);
    let mut kept: Vec<&str> = Vec::new();
    set.into_iter()
        .filter(|(_, name, _)| {
            let first = !kept.contains(name);
            if first {
                kept.push(name);
            }
            first
        })
        .map(|(_, _, mark)| mark)
        .collect()
}

/// A mark with `type` only, or for a `link` with its attributes normalized as a link without
/// `text`.
fn canonical_mark(name: &str, mark: &Value) -> Value {
    let mut canonical = Map::new();
    canonical.insert("type".to_owned(), Value::from(name));
    if Mark::of(mark) == Some(Mark::Link) {
        let attrs = match mark_link(mark).map(|link| link.write()) {
            Some(Value::Object(mut attrs)) => {
                attrs.shift_remove("text");
                Value::Object(attrs)
            }
            _ => mark.get("attrs").cloned().unwrap_or(Value::Null),
        };
        canonical.insert("attrs".to_owned(), attrs);
    }
    Value::Object(canonical)
}

/// Step 8: `\r\n` and a lone `\r` become `\n`.
fn line_feeds(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::schema::rich_text::MARK_ORDER;

    fn order() -> Vec<String> {
        MARK_ORDER.iter().map(|mark| (*mark).to_owned()).collect()
    }

    #[test]
    fn null_and_a_doc_without_content_are_the_empty_document() {
        let empty = json!({ "type": "doc", "content": [ { "type": "paragraph" } ] });
        for value in [
            json!(null),
            json!({ "type": "doc" }),
            json!({ "type": "doc", "content": [] }),
            json!({ "type": "doc", "content": [ { "type": "text", "text": "" } ] }),
        ] {
            assert_eq!(canonical(&value, &order()), empty, "{value}");
        }
    }

    #[test]
    fn line_endings_become_line_feeds_and_nothing_else_changes() {
        assert_eq!(line_feeds("  a  b \r\nc \r\rd\n"), "  a  b \nc \n\nd\n");
    }

    #[test]
    fn a_mark_set_is_sorted_and_keeps_the_first_of_a_type() {
        let marks = json!([
            { "type": "code" },
            { "type": "bold", "attrs": { "x": 1 } },
            { "type": "link", "attrs": { "type": "url", "url": "https://a.example" } },
            { "type": "link", "attrs": { "type": "url", "url": "https://b.example" } },
            { "type": "bold" }
        ]);
        assert_eq!(
            mark_set(Some(&marks), &order()),
            [
                json!({ "type": "link", "attrs": { "type": "url", "url": "https://a.example", "new_tab": false } }),
                json!({ "type": "bold" }),
                json!({ "type": "code" }),
            ]
        );
    }

    #[test]
    fn canonicalization_is_idempotent() {
        let value = json!({ "type": "doc", "x": 1, "content": [
            { "type": "orderedList", "attrs": { "start": 3.0, "type": null }, "content": [
                { "type": "listItem", "content": [ { "type": "paragraph", "content": [
                    { "type": "text", "text": "a\r\n", "marks": [ { "type": "italic" }, { "type": "bold" } ] },
                    { "type": "text", "text": "b", "marks": [ { "type": "bold" }, { "type": "italic" } ] },
                    { "type": "hardBreak", "marks": [ { "type": "bold" } ], "text": "x" }
                ] } ] }
            ] },
            { "type": "codeBlock", "content": [ { "type": "text", "text": "" } ] },
            { "type": "image", "attrs": { "asset": "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAA1", "alt": "x" } }
        ] });
        let once = canonical(&value, &order());
        assert_eq!(
            once,
            json!({ "type": "doc", "content": [
                { "type": "orderedList", "attrs": { "start": 3 }, "content": [
                    { "type": "listItem", "content": [ { "type": "paragraph", "content": [
                        { "type": "text", "marks": [ { "type": "bold" }, { "type": "italic" } ], "text": "a\nb" },
                        { "type": "hardBreak" }
                    ] } ] }
                ] },
                { "type": "codeBlock", "attrs": { "language": null } },
                { "type": "image", "attrs": { "asset": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1" } }
            ] })
        );
        assert_eq!(canonical(&once, &order()), once);
    }
}
