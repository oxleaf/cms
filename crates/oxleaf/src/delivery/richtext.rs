//! Rich text for a page: [`resolve`] turns a stored value into a [`RichText`] with known nodes,
//! marks and attributes only, internal links, images and videos resolved for the site;
//! [`RichText::to_html`] renders it for a server-side renderer.
//!
//! The resolution never fails: what it cannot use is dropped. It does not depend on a field's rich
//! text profile, so it works for stored documents and for unsaved preview state alike.

use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

use super::plan::{ResolvedRefs, embed_props, page_href, tel_href};
use super::props::LinkedAsset;
use super::url::{UrlPolicy, sanitize_url};
use crate::asset::AssetKind;
use crate::id::{AssetId, LeafId};

/// The deepest level below `doc` a node may sit at; a deeper node is dropped with its subtree.
pub const RICH_TEXT_MAX_DEPTH: usize = 32;

const NODE_TYPES: [&str; 15] = [
    "paragraph",
    "heading",
    "blockquote",
    "bulletList",
    "orderedList",
    "listItem",
    "codeBlock",
    "horizontalRule",
    "hardBreak",
    "image",
    "embed",
    "table",
    "tableRow",
    "tableHeader",
    "tableCell",
];

const MARK_TYPES: [&str; 6] = ["bold", "italic", "underline", "strike", "code", "link"];

const BLOCK_CHILDREN: [&str; 10] = [
    "paragraph",
    "heading",
    "blockquote",
    "bulletList",
    "orderedList",
    "codeBlock",
    "horizontalRule",
    "table",
    "image",
    "embed",
];

/// A resolved rich text document: the ProseMirror shape with Tiptap's node and mark names. Its
/// JSON form is `RichTextDoc`.
#[derive(Clone, Debug, PartialEq)]
pub struct RichText {
    doc: Value,
}

impl Serialize for RichText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.doc.serialize(serializer)
    }
}

/// How [`RichText::to_html`] renders images.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderOptions {
    /// The transform an image is rendered with when the asset has it; else the original.
    pub image_transform: Option<String>,
}

/// Resolves a stored rich text value for one site: `None` for a value that is not a document.
/// Page and asset links, images and the posters of videos are looked up in `refs`; a link that does
/// not resolve loses its mark, an image that does not resolve to an image asset is dropped, and so
/// is an embed that names no video.
#[must_use]
pub fn resolve(stored: &Value, refs: &ResolvedRefs) -> Option<RichText> {
    let object = stored.as_object()?;
    if object.get("type").and_then(Value::as_str) != Some("doc") {
        return None;
    }
    let content = Resolver { refs }.children("doc", object.get("content"), 1);
    let mut doc = Map::new();
    doc.insert("type".to_owned(), Value::from("doc"));
    if !content.is_empty() {
        doc.insert("content".to_owned(), Value::Array(content));
    }
    Some(RichText {
        doc: Value::Object(doc),
    })
}

impl RichText {
    /// A document in the JSON form of a resolved one, such as a rich text value of leaf props:
    /// `None` for a value that is not a document. The value need not have passed [`resolve`]:
    /// [`RichText::to_html`] keeps its output safe for any document.
    pub(crate) fn from_resolved(doc: &Value) -> Option<RichText> {
        (doc.get("type").and_then(Value::as_str) == Some("doc"))
            .then(|| RichText { doc: doc.clone() })
    }

    /// The document as JSON.
    #[must_use]
    pub fn as_json(&self) -> &Value {
        &self.doc
    }

    /// True when the document has no content.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        content(&self.doc).is_empty()
    }

    /// The HTML of the document's children, without a wrapper element and without white space
    /// between elements. An empty document renders as the empty string.
    ///
    /// The output is safe for a document that did not pass [`resolve`]: a link renders only with
    /// an `href` that [`sanitize_url`] allows, image sizes only as integers, and nothing deeper
    /// than [`RICH_TEXT_MAX_DEPTH`].
    ///
    /// A video is a link to its page at the provider: a player needs more than markup.
    #[must_use]
    pub fn to_html(&self, options: &RenderOptions) -> String {
        self.to_html_with(options, &video_link)
    }

    /// [`RichText::to_html`] with the player of a renderer: `player` gives the markup of an embed's
    /// props, or the empty string for one that names no video.
    pub(crate) fn to_html_with(
        &self,
        options: &RenderOptions,
        player: &dyn Fn(&Value) -> String,
    ) -> String {
        let mut html = String::new();
        Html { options, player }.blocks(content(&self.doc), 1, &mut html);
        html
    }
}

struct Resolver<'a> {
    refs: &'a ResolvedRefs,
}

impl Resolver<'_> {
    /// The resolved children of a node of type `parent`, from its stored `content`.
    fn children(&self, parent: &str, content: Option<&Value>, depth: usize) -> Vec<Value> {
        let mut placed = Vec::new();
        for node in content.and_then(Value::as_array).into_iter().flatten() {
            self.place(parent, node, depth, &mut placed);
        }
        if matches!(parent, "paragraph" | "heading" | "codeBlock") {
            merge_texts(placed)
        } else {
            placed
        }
    }

    /// Adds what a stored node becomes under `parent`: itself, its children in its place, or
    /// nothing.
    fn place(&self, parent: &str, node: &Value, depth: usize, placed: &mut Vec<Value>) {
        if depth > RICH_TEXT_MAX_DEPTH {
            return;
        }
        let Some(object) = node.as_object() else {
            return;
        };
        let node_type = object.get("type").and_then(Value::as_str).unwrap_or("");
        let known = node_type == "text" || NODE_TYPES.contains(&node_type);
        if !known || !allows(parent, node_type) {
            if node_type == "text" {
                return;
            }
            for child in object
                .get("content")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                self.place(parent, child, depth + 1, placed);
            }
            return;
        }
        let inline = matches!(parent, "paragraph" | "heading");
        let resolved = match node_type {
            "text" => {
                let Some(text) = object
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
                else {
                    return;
                };
                let marks = if parent == "codeBlock" {
                    Vec::new()
                } else {
                    self.marks(object.get("marks"))
                };
                new_node(
                    &[("type", "text".into()), ("text", text.into())],
                    None,
                    marks,
                )
            }
            "hardBreak" => new_node(
                &[("type", "hardBreak".into())],
                None,
                self.marks(object.get("marks")),
            ),
            "image" => {
                let Some(asset) = self.image(object.get("attrs")) else {
                    return;
                };
                let marks = if inline {
                    self.marks(object.get("marks"))
                } else {
                    Vec::new()
                };
                let attrs = Value::Object(Map::from_iter([("asset".to_owned(), asset)]));
                new_node(&[("type", "image".into()), ("attrs", attrs)], None, marks)
            }
            "embed" => {
                let Some(embed) = self.embed(object.get("attrs")) else {
                    return;
                };
                let attrs = Value::Object(Map::from_iter([("embed".to_owned(), embed)]));
                new_node(
                    &[("type", "embed".into()), ("attrs", attrs)],
                    None,
                    Vec::new(),
                )
            }
            "horizontalRule" => new_node(&[("type", "horizontalRule".into())], None, Vec::new()),
            _ => {
                let mut members = vec![("type", Value::from(node_type))];
                if let Some(attrs) = coerced_attrs(node_type, object.get("attrs")) {
                    members.push(("attrs", attrs));
                }
                let children = self.children(node_type, object.get("content"), depth + 1);
                new_node(&members, Some(children), Vec::new())
            }
        };
        placed.push(resolved);
    }

    /// The known marks in stored order, each type once, links resolved.
    fn marks(&self, stored: Option<&Value>) -> Vec<Value> {
        let mut seen: Vec<&str> = Vec::new();
        let mut marks = Vec::new();
        for mark in stored.and_then(Value::as_array).into_iter().flatten() {
            let Some(mark_type) = mark.get("type").and_then(Value::as_str) else {
                continue;
            };
            if !MARK_TYPES.contains(&mark_type) || seen.contains(&mark_type) {
                continue;
            }
            seen.push(mark_type);
            if mark_type == "link" {
                if let Some(attrs) = self.link(mark.get("attrs")) {
                    marks.push(Value::Object(Map::from_iter([
                        ("type".to_owned(), Value::from("link")),
                        ("attrs".to_owned(), attrs),
                    ])));
                }
            } else {
                marks.push(Value::Object(Map::from_iter([(
                    "type".to_owned(),
                    Value::from(mark_type),
                )])));
            }
        }
        marks
    }

    /// The attributes of a resolved link mark, from the stored typed link object.
    fn link(&self, attrs: Option<&Value>) -> Option<Value> {
        let attrs = attrs?.as_object()?;
        let text = |key: &str| attrs.get(key).and_then(Value::as_str);
        let new_tab = attrs
            .get("new_tab")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let (href, leaf, new_tab) = match text("type")? {
            "page" => {
                let id: LeafId = text("leaf")?.parse().ok()?;
                let target = self.refs.leaves.get(&id)?;
                let leaf = serde_json::to_value(target.id).ok()?;
                (page_href(target, attrs.get("suffix"))?, leaf, new_tab)
            }
            "asset" => {
                let id: AssetId = text("asset")?.parse().ok()?;
                let target = self.refs.assets.get(&id)?;
                let href = sanitize_url(&target.url, UrlPolicy::Link)?;
                return Some(serde_json::json!({
                    "href": href, "leaf": null, "new_tab": new_tab,
                    "asset": LinkedAsset::from(target)
                }));
            }
            "url" => (
                sanitize_url(text("url")?, UrlPolicy::Link)?,
                Value::Null,
                new_tab,
            ),
            "email" => (
                sanitize_url(&format!("mailto:{}", text("email")?), UrlPolicy::Link)?,
                Value::Null,
                false,
            ),
            "phone" => (
                sanitize_url(&tel_href(text("phone")?), UrlPolicy::Link)?,
                Value::Null,
                false,
            ),
            _ => return None,
        };
        Some(Value::Object(Map::from_iter([
            ("href".to_owned(), Value::from(href)),
            ("leaf".to_owned(), leaf),
            ("new_tab".to_owned(), Value::Bool(new_tab)),
        ])))
    }

    /// The JSON form of the image asset an image node names, when it resolves to an image.
    fn image(&self, attrs: Option<&Value>) -> Option<Value> {
        let id: AssetId = attrs?.get("asset")?.as_str()?.parse().ok()?;
        let asset = self.refs.assets.get(&id)?;
        if asset.kind != AssetKind::Image {
            return None;
        }
        serde_json::to_value(asset).ok()
    }

    /// The JSON form of the video an embed node names, as an embed field's props carry it.
    fn embed(&self, attrs: Option<&Value>) -> Option<Value> {
        serde_json::to_value(embed_props(attrs?, self.refs)?).ok()
    }
}

/// Whether a node of `child` type may sit directly in a node of `parent` type.
fn allows(parent: &str, child: &str) -> bool {
    match parent {
        "doc" | "blockquote" | "listItem" | "tableHeader" | "tableCell" => {
            BLOCK_CHILDREN.contains(&child)
        }
        "paragraph" | "heading" => matches!(child, "text" | "hardBreak" | "image"),
        "bulletList" | "orderedList" => child == "listItem",
        "table" => child == "tableRow",
        "tableRow" => matches!(child, "tableHeader" | "tableCell"),
        "codeBlock" => child == "text",
        _ => false,
    }
}

/// The attributes a node type has, every member coerced; `None` for a type without attributes.
fn coerced_attrs(node_type: &str, stored: Option<&Value>) -> Option<Value> {
    let member = |key: &str| stored.and_then(|attrs| attrs.get(key));
    let attrs: Vec<(&str, Value)> = match node_type {
        "heading" => vec![(
            "level",
            Value::from(integer(member("level")).map_or(2, |level| level.clamp(1, 6))),
        )],
        "orderedList" => vec![(
            "start",
            Value::from(
                integer(member("start"))
                    .filter(|start| *start >= 1)
                    .unwrap_or(1),
            ),
        )],
        "tableHeader" | "tableCell" => vec![
            ("colspan", Value::from(span(member("colspan")))),
            ("rowspan", Value::from(span(member("rowspan")))),
        ],
        "codeBlock" => vec![(
            "language",
            member("language")
                .and_then(Value::as_str)
                .filter(|language| is_language(language))
                .map_or(Value::Null, Value::from),
        )],
        _ => return None,
    };
    Some(Value::Object(
        attrs
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    ))
}

/// A JSON number without a fraction.
fn integer(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if let Some(integer) = value.as_i64() {
        return Some(integer);
    }
    let float = value.as_f64()?;
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a finite float without a fraction inside the i64 range converts exactly"
    )]
    (float.is_finite() && float.fract() == 0.0 && float.abs() < 9.0e15).then_some(float as i64)
}

fn span(value: Option<&Value>) -> i64 {
    integer(value)
        .filter(|n| (1..=1000).contains(n))
        .unwrap_or(1)
}

/// `^[a-z0-9+#-]{1,32}$`.
fn is_language(language: &str) -> bool {
    (1..=32).contains(&language.len())
        && language.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'#' | b'-')
        })
}

/// A resolved node: its members, its content when non-empty, its marks when non-empty.
fn new_node(members: &[(&str, Value)], content: Option<Vec<Value>>, marks: Vec<Value>) -> Value {
    let mut node: Map<String, Value> = members
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect();
    if let Some(content) = content.filter(|content| !content.is_empty()) {
        node.insert("content".to_owned(), Value::Array(content));
    }
    if !marks.is_empty() {
        node.insert("marks".to_owned(), Value::Array(marks));
    }
    Value::Object(node)
}

/// Adjacent text nodes with equal mark lists become one.
fn merge_texts(nodes: Vec<Value>) -> Vec<Value> {
    let mut merged: Vec<Value> = Vec::with_capacity(nodes.len());
    for node in nodes {
        if let Some(last) = merged.last_mut()
            && is_text(last)
            && is_text(&node)
            && last.get("marks") == node.get("marks")
        {
            let joined = format!(
                "{}{}",
                last["text"].as_str().unwrap_or_default(),
                node["text"].as_str().unwrap_or_default()
            );
            last["text"] = Value::from(joined);
            continue;
        }
        merged.push(node);
    }
    merged
}

fn is_text(node: &Value) -> bool {
    node.get("type").and_then(Value::as_str) == Some("text")
}

fn content(node: &Value) -> &[Value] {
    node.get("content")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn marks(node: &Value) -> &[Value] {
    node.get("marks")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn attr<'a>(node: &'a Value, key: &str) -> Option<&'a Value> {
    node.get("attrs")?.get(key)
}

struct Html<'a> {
    options: &'a RenderOptions,
    player: &'a dyn Fn(&Value) -> String,
}

impl Html<'_> {
    /// Sibling nodes at `depth` below `doc`. Like [`resolve`], nothing deeper than
    /// [`RICH_TEXT_MAX_DEPTH`] renders.
    fn blocks(&self, nodes: &[Value], depth: usize, html: &mut String) {
        if depth > RICH_TEXT_MAX_DEPTH {
            return;
        }
        for node in nodes {
            self.block(node, depth, html);
        }
    }

    fn block(&self, node: &Value, depth: usize, html: &mut String) {
        let node_type = node.get("type").and_then(Value::as_str).unwrap_or("");
        match node_type {
            "paragraph" => self.wrapped_inline("p", node, depth, html),
            "heading" => {
                let level = attr(node, "level")
                    .and_then(Value::as_i64)
                    .unwrap_or(2)
                    .clamp(1, 6);
                self.wrapped_inline(&format!("h{level}"), node, depth, html);
            }
            "blockquote" => self.wrapped_blocks("blockquote", "", node, depth, html),
            "bulletList" => self.wrapped_blocks("ul", "", node, depth, html),
            "orderedList" => {
                let start = attr(node, "start").and_then(Value::as_i64).unwrap_or(1);
                let attrs = if start == 1 {
                    String::new()
                } else {
                    format!(" start=\"{start}\"")
                };
                self.wrapped_blocks("ol", &attrs, node, depth, html);
            }
            "listItem" => self.wrapped_blocks("li", "", node, depth, html),
            "codeBlock" => {
                html.push_str("<pre><code");
                if let Some(language) = attr(node, "language").and_then(Value::as_str) {
                    html.push_str(" class=\"language-");
                    html.push_str(&escape_attr(language));
                    html.push('"');
                }
                html.push('>');
                self.inline(content(node), depth + 1, html);
                html.push_str("</code></pre>");
            }
            "horizontalRule" => html.push_str("<hr>"),
            "table" => {
                html.push_str("<table><tbody>");
                self.blocks(content(node), depth + 1, html);
                html.push_str("</tbody></table>");
            }
            "tableRow" => self.wrapped_blocks("tr", "", node, depth, html),
            "tableHeader" | "tableCell" => {
                let tag = if node_type == "tableHeader" {
                    "th"
                } else {
                    "td"
                };
                let mut attrs = String::new();
                for key in ["colspan", "rowspan"] {
                    let n = attr(node, key).and_then(Value::as_i64).unwrap_or(1);
                    if n > 1 {
                        attrs.push_str(&format!(" {key}=\"{n}\""));
                    }
                }
                self.wrapped_blocks(tag, &attrs, node, depth, html);
            }
            "image" => self.image(node, html),
            "embed" => self.embed(node, html),
            "text" | "hardBreak" => self.inline(std::slice::from_ref(node), depth, html),
            _ => {}
        }
    }

    fn wrapped_blocks(
        &self,
        tag: &str,
        attrs: &str,
        node: &Value,
        depth: usize,
        html: &mut String,
    ) {
        html.push_str(&format!("<{tag}{attrs}>"));
        self.blocks(content(node), depth + 1, html);
        html.push_str(&format!("</{tag}>"));
    }

    fn wrapped_inline(&self, tag: &str, node: &Value, depth: usize, html: &mut String) {
        html.push_str(&format!("<{tag}>"));
        self.inline(content(node), depth + 1, html);
        html.push_str(&format!("</{tag}>"));
    }

    /// Inline siblings at `depth` below `doc`, with a stack of open marks, so a mark that spans
    /// several nodes is one element.
    fn inline(&self, nodes: &[Value], depth: usize, html: &mut String) {
        if depth > RICH_TEXT_MAX_DEPTH {
            return;
        }
        let mut open: Vec<&Value> = Vec::new();
        for node in nodes {
            let wanted = marks(node);
            let shared = open
                .iter()
                .zip(wanted)
                .take_while(|(open, wanted)| **open == *wanted)
                .count();
            while open.len() > shared {
                if let Some(mark) = open.pop() {
                    html.push_str(close_tag(mark));
                }
            }
            for mark in &wanted[shared..] {
                html.push_str(&open_tag(mark));
                open.push(mark);
            }
            match node.get("type").and_then(Value::as_str) {
                Some("text") => {
                    html.push_str(&escape_text(
                        node.get("text").and_then(Value::as_str).unwrap_or_default(),
                    ));
                }
                Some("hardBreak") => html.push_str("<br>"),
                Some("image") => self.image(node, html),
                _ => {}
            }
        }
        while let Some(mark) = open.pop() {
            html.push_str(close_tag(mark));
        }
    }

    fn image(&self, node: &Value, html: &mut String) {
        let Some(asset) = attr(node, "asset") else {
            return;
        };
        let text = |value: &Value, key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let alt = escape_attr(&text(asset, "alt"));
        let transform = self
            .options
            .image_transform
            .as_deref()
            .and_then(|handle| asset.get("transforms")?.get(handle));
        let fallback = transform.and_then(|transform| {
            transform
                .get("sources")?
                .as_array()?
                .last()?
                .get("srcset")?
                .as_str()
        });
        if let (Some(transform), Some(srcset)) = (transform, fallback) {
            html.push_str(&format!(
                "<img src=\"{}\" srcset=\"{}\" width=\"{}\" height=\"{}\" alt=\"{alt}\" loading=\"lazy\">",
                escape_attr(&text(transform, "src")),
                escape_attr(srcset),
                number(transform.get("width")),
                number(transform.get("height")),
            ));
            return;
        }
        html.push_str(&format!(
            "<img src=\"{}\"",
            escape_attr(&text(asset, "url"))
        ));
        for key in ["width", "height"] {
            if let Some(n) = asset.get(key).and_then(Value::as_u64) {
                html.push_str(&format!(" {key}=\"{n}\""));
            }
        }
        html.push_str(&format!(" alt=\"{alt}\" loading=\"lazy\">"));
    }

    /// The player, in a `figure` when the video has a caption.
    fn embed(&self, node: &Value, html: &mut String) {
        let Some(embed) = attr(node, "embed") else {
            return;
        };
        let player = (self.player)(embed);
        let caption = embed
            .get("caption")
            .and_then(Value::as_str)
            .filter(|caption| !caption.is_empty());
        match caption {
            Some(caption) if !player.is_empty() => html.push_str(&format!(
                "<figure>{player}<figcaption>{}</figcaption></figure>",
                escape_text(caption)
            )),
            _ => html.push_str(&player),
        }
    }
}

/// An embed as a link to the video's page, with the title or else the URL as its text.
fn video_link(embed: &Value) -> String {
    let text = |name: &str| embed.get(name).and_then(Value::as_str);
    let Some(url) = text("url").and_then(|url| sanitize_url(url, UrlPolicy::Web)) else {
        return String::new();
    };
    let label = text("title")
        .filter(|title| !title.is_empty())
        .unwrap_or(&url);
    format!(
        "<p><a href=\"{}\">{}</a></p>",
        escape_attr(&url),
        escape_text(label)
    )
}

/// An image size: the digits of an integer, else the empty string.
fn number(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_u64)
        .map(|n| n.to_string())
        .unwrap_or_default()
}

/// The `href` of a link mark when [`sanitize_url`] allows it. A link mark without one opens and
/// closes no element, so its text stays.
fn link_href(mark: &Value) -> Option<String> {
    sanitize_url(attr(mark, "href")?.as_str()?, UrlPolicy::Link)
}

fn open_tag(mark: &Value) -> String {
    match mark.get("type").and_then(Value::as_str) {
        Some("bold") => "<strong>".to_owned(),
        Some("italic") => "<em>".to_owned(),
        Some("underline") => "<u>".to_owned(),
        Some("strike") => "<s>".to_owned(),
        Some("code") => "<code>".to_owned(),
        Some("link") => {
            let Some(href) = link_href(mark) else {
                return String::new();
            };
            let new_tab = attr(mark, "new_tab")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if new_tab {
                format!(
                    "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">",
                    escape_attr(&href)
                )
            } else {
                format!("<a href=\"{}\">", escape_attr(&href))
            }
        }
        _ => String::new(),
    }
}

fn close_tag(mark: &Value) -> &'static str {
    match mark.get("type").and_then(Value::as_str) {
        Some("bold") => "</strong>",
        Some("italic") => "</em>",
        Some("underline") => "</u>",
        Some("strike") => "</s>",
        Some("code") => "</code>",
        Some("link") if link_href(mark).is_some() => "</a>",
        _ => "",
    }
}

fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_attr(text: &str) -> String {
    escape_text(text).replace('"', "&quot;")
}
