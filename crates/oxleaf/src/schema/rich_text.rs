//! The rich text profile of a field and the catalogue the description carries once.

use serde_json::Value;

use super::LinkType;

/// The optional nodes in catalogue order: the order of `nodes` in a profile.
pub(crate) const NODE_ORDER: [&str; 10] = [
    "heading",
    "bulletList",
    "orderedList",
    "listItem",
    "blockquote",
    "codeBlock",
    "horizontalRule",
    "image",
    "embed",
    "hardBreak",
];

/// The mark order: the order of `marks` in a profile and of every mark set.
pub(crate) const MARK_ORDER: [&str; 6] = ["link", "bold", "italic", "underline", "strike", "code"];

/// The URL schemes a `url` link may have.
pub(crate) const URL_SCHEMES: [&str; 2] = ["http", "https"];

/// The features `allow(...)` and `deny(...)` name, each with whether the default profile has it.
pub(crate) const FEATURES: [(&str, bool); 15] = [
    ("bold", true),
    ("italic", true),
    ("link", true),
    ("heading", true),
    ("bullet_list", true),
    ("ordered_list", true),
    ("blockquote", true),
    ("hard_break", true),
    ("underline", false),
    ("strike", false),
    ("code", false),
    ("code_block", false),
    ("horizontal_rule", false),
    ("image", false),
    ("embed", false),
];

/// The heading levels of the default profile.
const DEFAULT_HEADING_LEVELS: [u8; 2] = [2, 3];

/// Which nodes, marks, heading levels and link types a rich text field allows. `doc`,
/// `paragraph` and `text` are always on and never listed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RichTextProfile {
    /// The optional nodes that are on, in catalogue order.
    pub nodes: Vec<String>,
    /// The marks that are on, in mark order.
    pub marks: Vec<String>,
    /// Ascending; empty when `heading` is off.
    pub heading_levels: Vec<u8>,
    /// Empty when `link` is off.
    pub link_types: Vec<LinkType>,
}

impl RichTextProfile {
    /// The profile from a field's attributes: the default profile with the features of `allow`
    /// added and those of `deny` removed, the heading levels of `headings` (default 2 and 3), and
    /// the link types of `link_types` (default all). Unknown feature names are ignored here;
    /// the derive rejects them at compile time.
    #[must_use]
    pub fn from_features(
        allow: &[&str],
        deny: &[&str],
        headings: Option<&[u8]>,
        link_types: Option<&[LinkType]>,
    ) -> RichTextProfile {
        let on = |feature: &str| {
            let default = FEATURES
                .iter()
                .any(|(name, default)| *name == feature && *default);
            (default || allow.contains(&feature)) && !deny.contains(&feature)
        };

        let node_on = |node: &str| match node {
            "heading" => on("heading"),
            "bulletList" => on("bullet_list"),
            "orderedList" => on("ordered_list"),
            "listItem" => on("bullet_list") || on("ordered_list"),
            "blockquote" => on("blockquote"),
            "codeBlock" => on("code_block"),
            "horizontalRule" => on("horizontal_rule"),
            "image" => on("image"),
            "embed" => on("embed"),
            "hardBreak" => on("hard_break"),
            _ => false,
        };
        let nodes = NODE_ORDER
            .iter()
            .filter(|node| node_on(node))
            .map(|node| (*node).to_owned())
            .collect();
        let marks = MARK_ORDER
            .iter()
            .filter(|mark| on(mark))
            .map(|mark| (*mark).to_owned())
            .collect();

        let heading_levels = if on("heading") {
            let mut levels =
                headings.map_or_else(|| DEFAULT_HEADING_LEVELS.to_vec(), <[u8]>::to_vec);
            levels.sort_unstable();
            levels.dedup();
            levels
        } else {
            Vec::new()
        };
        let link_types = if on("link") {
            link_types.map_or_else(|| LinkType::ALL.to_vec(), <[LinkType]>::to_vec)
        } else {
            Vec::new()
        };

        RichTextProfile {
            nodes,
            marks,
            heading_levels,
            link_types,
        }
    }

    /// The `options` object of a rich text field.
    pub(crate) fn to_value(&self) -> Value {
        super::description::object([
            ("nodes", strings(&self.nodes)),
            ("marks", strings(&self.marks)),
            (
                "heading_levels",
                Value::Array(
                    self.heading_levels
                        .iter()
                        .map(|level| Value::from(*level))
                        .collect(),
                ),
            ),
            (
                "link_types",
                Value::Array(
                    self.link_types
                        .iter()
                        .map(|link_type| Value::from(link_type.wire()))
                        .collect(),
                ),
            ),
        ])
    }
}

impl Default for RichTextProfile {
    /// The default profile: what the editor toolbar offers.
    fn default() -> RichTextProfile {
        RichTextProfile::from_features(&[], &[], None, None)
    }
}

/// What the description carries once for every rich text field: the mark order and the URL
/// schemes a `url` link may have.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RichTextCatalog {
    /// The order of `marks` in a profile and of every mark set: `link`, `bold`, `italic`,
    /// `underline`, `strike`, `code`.
    pub mark_order: Vec<String>,
    /// `["http", "https"]`.
    pub url_schemes: Vec<String>,
}

impl Default for RichTextCatalog {
    fn default() -> RichTextCatalog {
        RichTextCatalog {
            mark_order: MARK_ORDER.iter().map(|mark| (*mark).to_owned()).collect(),
            url_schemes: URL_SCHEMES
                .iter()
                .map(|scheme| (*scheme).to_owned())
                .collect(),
        }
    }
}

impl RichTextCatalog {
    pub(crate) fn to_value(&self) -> Value {
        super::description::object([
            ("mark_order", strings(&self.mark_order)),
            ("url_schemes", strings(&self.url_schemes)),
        ])
    }
}

fn strings(values: &[String]) -> Value {
    Value::Array(
        values
            .iter()
            .map(|value| Value::from(value.as_str()))
            .collect(),
    )
}

/// The plain text of a rich text value, for the search index: the texts of its `text` nodes in
/// document order, with one `\n` for every `hardBreak` and one `\n` between the texts of two
/// different text blocks (`paragraph`, `heading`, `codeBlock`). Text blocks without text add
/// nothing. The same text as `RichText::plain_text`.
#[must_use]
pub fn rich_text_plain(value: &Value) -> String {
    let mut blocks = Vec::new();
    collect_text_blocks(value, &mut blocks);
    blocks.join("\n")
}

/// True when the value has a `text` node with a character other than U+0009, U+000A, U+000D and
/// U+0020, or an `image` or `embed` node: the opposite of empty.
pub(crate) fn has_content(node: &Value) -> bool {
    match node_type(node) {
        Some("image" | "embed") => true,
        Some("text") => node
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|text| text.chars().any(|c| !matches!(c, '\t' | '\n' | '\r' | ' '))),
        _ => children(node).iter().any(has_content),
    }
}

fn node_type(node: &Value) -> Option<&str> {
    node.get("type").and_then(Value::as_str)
}

fn children(node: &Value) -> &[Value] {
    node.get("content")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The text of every text block (`paragraph`, `heading`, `codeBlock`) that has a text node.
fn collect_text_blocks(node: &Value, blocks: &mut Vec<String>) {
    match node_type(node) {
        Some("paragraph" | "heading" | "codeBlock") => {
            let mut text = String::new();
            let mut has_text = false;
            for child in children(node) {
                match node_type(child) {
                    Some("text") => {
                        if let Some(part) = child.get("text").and_then(Value::as_str)
                            && !part.is_empty()
                        {
                            text.push_str(part);
                            has_text = true;
                        }
                    }
                    Some("hardBreak") => text.push('\n'),
                    _ => {}
                }
            }
            if has_text {
                blocks.push(text);
            }
        }
        _ => {
            for child in children(node) {
                collect_text_blocks(child, blocks);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(profile: &RichTextProfile) -> String {
        serde_json::to_string(&profile.to_value()).expect("JSON")
    }

    #[test]
    fn the_default_profile_is_the_toolbar() {
        assert_eq!(
            value(&RichTextProfile::default()),
            r#"{"nodes":["heading","bulletList","orderedList","listItem","blockquote","hardBreak"],"marks":["link","bold","italic"],"heading_levels":[2,3],"link_types":["page","url","email","phone","asset"]}"#
        );
    }

    #[test]
    fn allow_adds_and_deny_removes() {
        let full = RichTextProfile::from_features(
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
            None,
        );
        assert_eq!(
            full.nodes,
            [
                "heading",
                "bulletList",
                "orderedList",
                "listItem",
                "blockquote",
                "codeBlock",
                "horizontalRule",
                "image",
                "hardBreak"
            ]
        );
        assert_eq!(
            full.marks,
            ["link", "bold", "italic", "underline", "strike", "code"]
        );
        assert_eq!(full.heading_levels, [1, 2, 3, 4, 5, 6]);

        let bare = RichTextProfile::from_features(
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
            None,
        );
        assert_eq!(
            value(&bare),
            r#"{"nodes":[],"marks":[],"heading_levels":[],"link_types":[]}"#
        );

        let one_list = RichTextProfile::from_features(&[], &["bullet_list"], None, None);
        assert!(one_list.nodes.contains(&"listItem".to_owned()));
        assert!(!one_list.nodes.contains(&"bulletList".to_owned()));
    }

    #[test]
    fn link_types_narrow_the_link_mark() {
        let mail_only = RichTextProfile::from_features(&[], &[], None, Some(&[LinkType::Email]));
        assert_eq!(mail_only.link_types, [LinkType::Email]);
    }

    #[test]
    fn the_catalog_has_the_mark_order_and_the_url_schemes() {
        assert_eq!(
            serde_json::to_string(&RichTextCatalog::default().to_value()).expect("JSON"),
            r#"{"mark_order":["link","bold","italic","underline","strike","code"],"url_schemes":["http","https"]}"#
        );
    }
}
