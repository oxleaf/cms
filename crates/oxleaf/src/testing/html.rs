//! A small reader of the HTML a site page answers, for tests that look for elements by tag or
//! attribute and read their text: `HtmlPage::parse(&response.text())`.
//!
//! It reads well-formed markup as a renderer writes it: start and end tags, the void elements,
//! comments, a document type, and `script` and `style` as raw text. It does not repair markup.

/// The elements that never have an end tag.
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// The elements whose content is raw text.
const RAW: [&str; 2] = ["script", "style"];

/// A parsed page: its elements in document order.
#[derive(Clone, Debug)]
pub struct HtmlPage {
    source: String,
    elements: Vec<HtmlElement>,
}

/// One element of an [`HtmlPage`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HtmlElement {
    /// The tag name in lower case.
    pub tag: String,
    /// The attributes in source order, names in lower case, values with entities decoded.
    pub attrs: Vec<(String, String)>,
    /// The byte range of the element's content in the source.
    inner: std::ops::Range<usize>,
}

impl HtmlPage {
    /// Reads `html`.
    #[must_use]
    pub fn parse(html: &str) -> HtmlPage {
        let mut elements: Vec<HtmlElement> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        let bytes = html.as_bytes();
        let mut at = 0;
        while let Some(offset) = html[at..].find('<') {
            let start = at + offset;
            let rest = &html[start..];
            if rest.starts_with("<!--") {
                at = rest
                    .find("-->")
                    .map_or(html.len(), |end| start + end + "-->".len());
                continue;
            }
            let Some(close) = rest.find('>') else {
                break;
            };
            let end = start + close + 1;
            if rest.starts_with("<!") || rest.starts_with("<?") {
                at = end;
                continue;
            }
            if let Some(name) = rest.strip_prefix("</") {
                let name = tag_name(name);
                if let Some(position) = open.iter().rposition(|&index| elements[index].tag == name)
                {
                    for &index in &open[position..] {
                        if elements[index].inner.end == usize::MAX {
                            elements[index].inner.end = start;
                        }
                    }
                    open.truncate(position);
                }
                at = end;
                continue;
            }
            let name = tag_name(&rest[1..]);
            if name.is_empty() {
                at = start + 1;
                continue;
            }
            let attrs = attributes(&html[start + 1 + name.len()..end - 1]);
            let self_closing = bytes[end - 2] == b'/';
            let index = elements.len();
            elements.push(HtmlElement {
                tag: name.clone(),
                attrs,
                inner: end..usize::MAX,
            });
            if VOID.contains(&name.as_str()) || self_closing {
                elements[index].inner = end..end;
            } else if RAW.contains(&name.as_str()) {
                let closing = format!("</{name}");
                let stop = html[end..]
                    .to_ascii_lowercase()
                    .find(&closing)
                    .map_or(html.len(), |found| end + found);
                elements[index].inner = end..stop;
                at = html[stop..]
                    .find('>')
                    .map_or(html.len(), |found| stop + found + 1);
                continue;
            } else {
                open.push(index);
            }
            at = end;
        }
        for index in open {
            elements[index].inner.end = html.len();
        }
        HtmlPage {
            source: html.to_owned(),
            elements,
        }
    }

    /// Every element, in document order.
    #[must_use]
    pub fn elements(&self) -> &[HtmlElement] {
        &self.elements
    }

    /// The elements with this tag, in document order.
    #[must_use]
    pub fn all(&self, tag: &str) -> Vec<&HtmlElement> {
        self.elements
            .iter()
            .filter(|element| element.tag == tag)
            .collect()
    }

    /// The elements that have this attribute, in document order.
    #[must_use]
    pub fn with_attr(&self, name: &str) -> Vec<&HtmlElement> {
        self.elements
            .iter()
            .filter(|element| element.attr(name).is_some())
            .collect()
    }

    /// The first element whose attribute `name` has the value `value`.
    #[must_use]
    pub fn find_attr(&self, name: &str, value: &str) -> Option<&HtmlElement> {
        self.elements
            .iter()
            .find(|element| element.attr(name) == Some(value))
    }

    /// The elements inside `outer`, in document order.
    #[must_use]
    pub fn inside(&self, outer: &HtmlElement) -> Vec<&HtmlElement> {
        let outer_start = outer.inner.start;
        let outer_end = outer.inner.end;
        self.elements
            .iter()
            .filter(|element| element.inner.start > outer_start && element.inner.end <= outer_end)
            .filter(|element| !std::ptr::eq(*element, outer))
            .collect()
    }

    /// The markup inside an element.
    #[must_use]
    pub fn inner_html(&self, element: &HtmlElement) -> String {
        self.source[element.inner.clone()].to_owned()
    }

    /// The text inside an element: its markup without tags, comments and white space at either
    /// end, with entities decoded.
    #[must_use]
    pub fn text(&self, element: &HtmlElement) -> String {
        let inner = &self.source[element.inner.clone()];
        let mut text = String::new();
        let mut rest = inner;
        while let Some(start) = rest.find('<') {
            text.push_str(&rest[..start]);
            rest = &rest[start..];
            let skip = if rest.starts_with("<!--") {
                rest.find("-->").map_or(rest.len(), |end| end + "-->".len())
            } else {
                rest.find('>').map_or(rest.len(), |end| end + 1)
            };
            rest = &rest[skip..];
        }
        text.push_str(rest);
        decode(text.trim())
    }
}

impl HtmlElement {
    /// The value of an attribute; `Some("")` for an attribute without a value.
    #[must_use]
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.as_str())
    }
}

/// The tag name at the start of `text`, in lower case.
fn tag_name(text: &str) -> String {
    text.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase()
}

/// The attributes of a start tag's text after its name.
fn attributes(text: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let mut chars = text.trim_end_matches('/').chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace() || *c == '/').is_some() {}
        let name: String =
            std::iter::from_fn(|| chars.next_if(|c| !c.is_whitespace() && *c != '=' && *c != '/'))
                .collect();
        if name.is_empty() {
            break;
        }
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        let mut value = String::new();
        if chars.next_if_eq(&'=').is_some() {
            while chars.next_if(|c| c.is_whitespace()).is_some() {}
            match chars.next_if(|c| *c == '"' || *c == '\'') {
                Some(quote) => {
                    value = std::iter::from_fn(|| chars.next_if(|c| *c != quote)).collect();
                    chars.next();
                }
                None => {
                    value = std::iter::from_fn(|| chars.next_if(|c| !c.is_whitespace())).collect();
                }
            }
        }
        attrs.push((name.to_ascii_lowercase(), decode(&value)));
    }
    attrs
}

/// The text with the entities a renderer writes decoded.
fn decode(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&#x2f;", "/")
        .replace("&#x2F;", "/")
        .replace("&nbsp;", "\u{a0}")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::HtmlPage;

    #[test]
    fn elements_attributes_and_text_are_read_in_document_order() {
        let page = HtmlPage::parse(
            "<!DOCTYPE html><html lang=en><head><meta charset=\"utf-8\"><script>if (a<b) {}</script>\
             </head><body><nav aria-label=\"Main menu\"><a href=\"/\">Home</a><a href='/x'>A &amp; B\
             </a></nav><!-- <h1>no</h1> --><h1 class=\"t\">Hello <strong>there</strong></h1><img src=\"/i\" alt>\
             <div data-x><p>in</p></div></body></html>",
        );

        let h1 = page.all("h1");
        assert_eq!(h1.len(), 1);
        assert_eq!(page.text(h1[0]), "Hello there");
        assert_eq!(h1[0].attr("class"), Some("t"));
        let nav = page.find_attr("aria-label", "Main menu").expect("the nav");
        let links: Vec<String> = page
            .inside(nav)
            .into_iter()
            .filter(|element| element.tag == "a")
            .map(|link| page.text(link))
            .collect();
        assert_eq!(links, ["Home", "A & B"]);
        assert_eq!(page.all("img")[0].attr("alt"), Some(""));
        assert_eq!(page.all("html")[0].attr("lang"), Some("en"));
        assert_eq!(page.all("script").len(), 1);
        assert_eq!(page.inner_html(page.all("script")[0]), "if (a<b) {}");
        let div = page.with_attr("data-x");
        assert_eq!(div.len(), 1);
        assert_eq!(page.inner_html(div[0]), "<p>in</p>");
    }
}
