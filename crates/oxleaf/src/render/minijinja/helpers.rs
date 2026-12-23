//! The `oxleaf_` helpers of the views. Every helper that returns markup returns it as safe markup,
//! with every value inside it escaped; every helper gives the empty string for `none`.

use laravel::view::minijinja::value::{Kwargs, Rest};
use laravel::view::minijinja::{Environment, Error, ErrorKind, State, Value};
use serde_json::Value as Json;

use super::embed::{EmbedOptions, embed_markup};
use crate::delivery::{RenderOptions, RichText, UrlPolicy, sanitize_url};

/// Adds the helpers to the environment. Their names start with `oxleaf_`, so they do not take the
/// place of an app's own helper.
pub(super) fn register(environment: &mut Environment<'static>) {
    environment.add_function("oxleaf_t", translate);
    environment.add_function("oxleaf_blocks", blocks);
    environment.add_function("oxleaf_block_attrs", |block: Value| {
        Value::from_safe_string(block_attrs(&json(&block)))
    });
    environment.add_filter("oxleaf_richtext", richtext);
    environment.add_function("oxleaf_image", image);
    environment.add_function("oxleaf_image_url", image_url);
    environment.add_function("oxleaf_embed", embed);
    environment.add_function("oxleaf_link_attrs", |link: Value| {
        Value::from_safe_string(link_attrs(&json(&link)))
    });
    environment.add_function("oxleaf_route", route);
}

/// `oxleaf_route(leaf, "quote")`, `oxleaf_route(leaf, "page", number=2)`: the link to a route of
/// a leaf on the current site, from the leaf's `content_type` and `href` (`leaf`, a reference) and
/// the route's parameters; the empty string when the leaf's content type has no such route there
/// or a parameter is missing or does not fit (delivery.md 2.9).
#[allow(
    clippy::needless_pass_by_value,
    reason = "minijinja passes arguments by value"
)]
fn route(leaf: Value, name: &str, kwargs: Kwargs) -> Result<Value, Error> {
    let mut params = serde_json::Map::new();
    for argument in kwargs.args() {
        params.insert(argument.to_owned(), json(&kwargs.get::<Value>(argument)?));
    }
    let leaf = json(&leaf);
    let (Some(content_type), Some(href)) = (
        leaf.get("content_type").and_then(Json::as_str),
        leaf.get("href").and_then(Json::as_str),
    ) else {
        return Ok(Value::from(""));
    };
    let Some(context) = crate::site::current() else {
        return Ok(Value::from(""));
    };
    let std::task::Poll::Ready(Ok(delivery)) =
        crate::install::poll_once(laravel::resolve::<crate::delivery::Delivery>())
    else {
        return Ok(Value::from(""));
    };
    let link = delivery
        .route_href(&context.site, content_type, href, name, &params)
        .unwrap_or_default();
    Ok(Value::from(link))
}

/// Return an ordinary string so the template engine escapes every argument and the text.
#[allow(
    clippy::needless_pass_by_value,
    reason = "minijinja passes keyword arguments by value"
)]
fn translate(key: &str, kwargs: Kwargs) -> Result<String, Error> {
    let site = crate::site::current();
    let strings = site
        .as_ref()
        .and_then(|cx| cx.site.strings())
        .ok_or_else(|| Error::new(ErrorKind::InvalidOperation, "oxleaf_t: no site catalogue"))?;
    let mut args = serde_json::Map::new();
    for name in kwargs.args() {
        args.insert(name.to_owned(), json(&kwargs.get::<Value>(name)?));
    }
    strings
        .translate(key, &args)
        .map_err(|message| Error::new(ErrorKind::InvalidOperation, format!("oxleaf_t: {message}")))
}

/// `oxleaf_blocks(value)`: each block of a blocks field value, in order, through the view
/// `blocks.{_type}` with the variables of the calling view, `block` and `attrs`.
fn blocks(state: &State<'_, '_>, value: Value) -> Result<Value, Error> {
    if value.is_none() || value.is_undefined() {
        return Ok(Value::from_safe_string(String::new()));
    }
    let variables: Vec<(String, Value)> = state
        .known_variables()
        .into_iter()
        .filter(|name| *name != "block" && *name != "attrs")
        .filter_map(|name| state.lookup(&name).map(|value| (name.into_owned(), value)))
        .collect();
    let mut html = String::new();
    for block in value.try_iter()? {
        let Some(block_type) = block
            .get_attr("_type")
            .ok()
            .and_then(|kind| kind.as_str().map(str::to_owned))
        else {
            continue;
        };
        let view = format!("blocks.{block_type}");
        let template = state.env().get_template(&view).map_err(|error| {
            Error::new(
                ErrorKind::TemplateNotFound,
                format!("oxleaf_blocks: the view `{view}` of the block `{block_type}` is missing"),
            )
            .with_source(error)
        })?;
        let attrs = Value::from_safe_string(block_attrs(&json(&block)));
        let context: Value = variables
            .iter()
            .cloned()
            .chain([("block".to_owned(), block), ("attrs".to_owned(), attrs)])
            .collect();
        html.push_str(&template.render(context)?);
    }
    Ok(Value::from_safe_string(html))
}

/// The attributes that mark a block's root element.
fn block_attrs(block: &Json) -> String {
    let field = |name: &str| block.get(name).and_then(Json::as_str);
    match (field("_uid"), field("_type")) {
        (Some(uid), Some(block_type)) => format!(
            "data-oxleaf-uid=\"{}\" data-oxleaf-block=\"{}\"",
            escape(uid),
            escape(block_type)
        ),
        _ => String::new(),
    }
}

/// `value|oxleaf_richtext`, `value|oxleaf_richtext(image_transform="card", consent_url=none)`: the
/// HTML of a rich text value. A video in it is the player of `oxleaf_embed`, whose poster has the
/// images' transform and whose `consent_url` is the one given here.
#[allow(
    clippy::needless_pass_by_value,
    reason = "minijinja passes keyword arguments by value"
)]
fn richtext(value: Value, image_transform: Option<String>, kwargs: Kwargs) -> Result<Value, Error> {
    let image_transform = keyword(&kwargs, "image_transform", image_transform)?;
    let player = EmbedOptions {
        transform: image_transform.clone(),
        consent_url: keyword(&kwargs, "consent_url", None)?,
        nonce: laravel::view::csp_nonce(),
        ..EmbedOptions::default()
    };
    kwargs.assert_all_used()?;
    let html = RichText::from_resolved(&json(&value))
        .map(|doc| {
            doc.to_html_with(&RenderOptions { image_transform }, &|embed| {
                embed_markup(embed, &player)
            })
        })
        .unwrap_or_default();
    Ok(Value::from_safe_string(html))
}

/// `oxleaf_image(asset, transform=none, sizes=none, class=none, loading="lazy")`.
#[allow(
    clippy::needless_pass_by_value,
    reason = "minijinja passes keyword arguments by value"
)]
fn image(asset: Value, positional: Rest<Value>, kwargs: Kwargs) -> Result<Value, Error> {
    if positional.len() > 4 {
        return Err(Error::from(ErrorKind::TooManyArguments));
    }
    let at = |index: usize| -> Result<Option<String>, Error> {
        match positional.get(index) {
            Some(value) if !value.is_none() && !value.is_undefined() => value
                .as_str()
                .map(|text| Some(text.to_owned()))
                .ok_or_else(|| {
                    Error::new(
                        ErrorKind::InvalidOperation,
                        "oxleaf_image: transform, sizes, class and loading are strings",
                    )
                }),
            _ => Ok(None),
        }
    };
    let options = ImageOptions {
        transform: keyword(&kwargs, "transform", at(0)?)?,
        sizes: keyword(&kwargs, "sizes", at(1)?)?,
        class: keyword(&kwargs, "class", at(2)?)?,
        loading: keyword(&kwargs, "loading", at(3)?)?,
    };
    kwargs.assert_all_used()?;
    Ok(Value::from_safe_string(image_markup(
        &json(&asset),
        &options,
    )))
}

/// `oxleaf_image_url(asset, transform=none)`.
#[allow(
    clippy::needless_pass_by_value,
    reason = "minijinja passes keyword arguments by value"
)]
fn image_url(asset: Value, transform: Option<String>, kwargs: Kwargs) -> Result<Value, Error> {
    let transform = keyword(&kwargs, "transform", transform)?;
    kwargs.assert_all_used()?;
    let asset = json(&asset);
    let url = transform
        .as_deref()
        .and_then(|handle| transform_of(&asset, handle))
        .and_then(|transform| transform.get("src"))
        .or_else(|| asset.get("url"))
        .and_then(Json::as_str)
        .unwrap_or_default();
    Ok(Value::from(url))
}

/// `oxleaf_embed(embed, transform=none, sizes=none, class=none, consent_url=none)`; the options
/// go by name.
#[allow(
    clippy::needless_pass_by_value,
    reason = "minijinja passes arguments by value"
)]
fn embed(embed: Value, kwargs: Kwargs) -> Result<Value, Error> {
    let options = EmbedOptions {
        transform: keyword(&kwargs, "transform", None)?,
        sizes: keyword(&kwargs, "sizes", None)?,
        class: keyword(&kwargs, "class", None)?,
        consent_url: keyword(&kwargs, "consent_url", None)?,
        nonce: laravel::view::csp_nonce(),
    };
    kwargs.assert_all_used()?;
    Ok(Value::from_safe_string(embed_markup(
        &json(&embed),
        &options,
    )))
}

/// The attributes of a link: `href`, and `target` and `rel` for a link that opens a new tab.
/// Nothing for a link whose `href` [`sanitize_url`] refuses.
fn link_attrs(link: &Json) -> String {
    let Some(href) = link
        .get("href")
        .and_then(Json::as_str)
        .and_then(|href| sanitize_url(href, UrlPolicy::Link))
    else {
        return String::new();
    };
    let mut attrs = format!("href=\"{}\"", escape(&href));
    if link.get("new_tab").and_then(Json::as_bool) == Some(true) {
        attrs.push_str(" target=\"_blank\" rel=\"noopener noreferrer\"");
    }
    attrs
}

/// What `oxleaf_image` was asked for.
#[derive(Debug, Default)]
pub(super) struct ImageOptions {
    pub(super) transform: Option<String>,
    pub(super) sizes: Option<String>,
    pub(super) class: Option<String>,
    /// The `loading` attribute; `lazy` when not given.
    pub(super) loading: Option<String>,
}

/// The image markup of an asset: an `img` with the transform when the asset has it, wrapped in a
/// `picture` with one `source` per format but the last when the transform has several; else the
/// original. Nothing for an asset that is not an image.
pub(super) fn image_markup(asset: &Json, options: &ImageOptions) -> String {
    if asset.get("kind").and_then(Json::as_str) != Some("image") {
        return String::new();
    }
    let alt = asset.get("alt").and_then(Json::as_str).unwrap_or_default();
    let loading = options.loading.as_deref().unwrap_or("lazy");
    let requested = options
        .transform
        .as_deref()
        .and_then(|handle| transform_of(asset, handle));
    let sources: &[Json] = requested
        .and_then(|transform| transform.get("sources"))
        .and_then(Json::as_array)
        .map_or(&[], Vec::as_slice);
    let fallback = sources
        .last()
        .and_then(|source| source.get("srcset"))
        .and_then(Json::as_str);
    // A transform without a fallback format is no transform to render.
    let transform = requested.filter(|_| fallback.is_some());

    let mut img = String::from("<img");
    let mut sizes_attr = String::new();
    let (source, size_of) = match transform {
        Some(transform) => (transform.get("src"), transform),
        None => (asset.get("url"), asset),
    };
    push_attr(
        &mut img,
        "src",
        source.and_then(Json::as_str).unwrap_or_default(),
    );
    if let (Some(_), Some(srcset)) = (transform, fallback) {
        push_attr(&mut img, "srcset", srcset);
        if let Some(sizes) = &options.sizes {
            push_attr(&mut sizes_attr, "sizes", sizes);
            img.push_str(&sizes_attr);
        }
    }
    for dimension in ["width", "height"] {
        if let Some(n) = size_of.get(dimension).and_then(Json::as_u64) {
            push_attr(&mut img, dimension, &n.to_string());
        }
    }
    push_attr(&mut img, "alt", alt);
    if let Some(class) = &options.class {
        push_attr(&mut img, "class", class);
    }
    push_attr(&mut img, "loading", loading);
    img.push('>');

    if transform.is_none() || sources.len() < 2 {
        return img;
    }
    let mut picture = String::from("<picture>");
    for source in &sources[..sources.len() - 1] {
        let field = |name: &str| source.get(name).and_then(Json::as_str);
        if let (Some(media_type), Some(srcset)) = (field("type"), field("srcset")) {
            picture.push_str("<source");
            push_attr(&mut picture, "type", media_type);
            push_attr(&mut picture, "srcset", srcset);
            picture.push_str(&sizes_attr);
            picture.push('>');
        }
    }
    picture.push_str(&img);
    picture.push_str("</picture>");
    picture
}

/// The transform of an asset by its handle, when the asset has it.
fn transform_of<'a>(asset: &'a Json, handle: &str) -> Option<&'a Json> {
    asset
        .get("transforms")
        .and_then(|transforms| transforms.get(handle))
        .filter(|transform| transform.is_object())
}

/// A keyword argument, or the positional one when the call gave no keyword of that name.
fn keyword(
    kwargs: &Kwargs,
    name: &str,
    positional: Option<String>,
) -> Result<Option<String>, Error> {
    if kwargs.has(name) {
        kwargs.get::<Option<String>>(name)
    } else {
        Ok(positional)
    }
}

/// ` name="value"`, the value escaped.
pub(super) fn push_attr(html: &mut String, name: &str, value: &str) {
    html.push(' ');
    html.push_str(name);
    html.push_str("=\"");
    html.push_str(&escape(value));
    html.push('"');
}

/// A template value as JSON: `none` and undefined are `null`.
fn json(value: &Value) -> Json {
    if value.is_undefined() {
        return Json::Null;
    }
    serde_json::to_value(value).unwrap_or(Json::Null)
}

/// Escapes `&`, `<`, `>` and `"` for text and double-quoted attribute values.
pub(super) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn photo() -> Json {
        json!({
            "kind": "image",
            "url": "/o.jpg",
            "width": 2400,
            "height": 1600,
            "alt": "A \"view\"",
            "transforms": {
                "card": {
                    "src": "/c-600.jpg",
                    "width": 600,
                    "height": 400,
                    "sources": [
                        { "type": "image/webp", "srcset": "/c-600.webp 600w" },
                        { "type": "image/jpeg", "srcset": "/c-600.jpg 600w" }
                    ]
                },
                "one": {
                    "src": "/o-1.jpg",
                    "width": 10,
                    "height": 5,
                    "sources": [{ "type": "image/jpeg", "srcset": "/o-1.jpg 10w" }]
                }
            }
        })
    }

    #[test]
    fn an_image_with_a_transform_of_two_formats_is_a_picture() {
        let options = ImageOptions {
            transform: Some("card".to_owned()),
            sizes: Some("100vw".to_owned()),
            class: Some("hero".to_owned()),
            loading: None,
        };

        assert_eq!(
            image_markup(&photo(), &options),
            "<picture><source type=\"image/webp\" srcset=\"/c-600.webp 600w\" sizes=\"100vw\">\
             <img src=\"/c-600.jpg\" srcset=\"/c-600.jpg 600w\" sizes=\"100vw\" width=\"600\" \
             height=\"400\" alt=\"A &quot;view&quot;\" class=\"hero\" loading=\"lazy\"></picture>"
        );
    }

    #[test]
    fn an_image_with_a_transform_of_one_format_is_an_img() {
        let options = ImageOptions {
            transform: Some("one".to_owned()),
            loading: Some("eager".to_owned()),
            ..ImageOptions::default()
        };

        assert_eq!(
            image_markup(&photo(), &options),
            "<img src=\"/o-1.jpg\" srcset=\"/o-1.jpg 10w\" width=\"10\" height=\"5\" \
             alt=\"A &quot;view&quot;\" loading=\"eager\">"
        );
    }

    #[test]
    fn an_image_without_the_transform_is_the_original_without_sizes() {
        let options = ImageOptions {
            transform: Some("nope".to_owned()),
            sizes: Some("50vw".to_owned()),
            ..ImageOptions::default()
        };

        assert_eq!(
            image_markup(&photo(), &options),
            "<img src=\"/o.jpg\" width=\"2400\" height=\"1600\" alt=\"A &quot;view&quot;\" \
             loading=\"lazy\">"
        );
    }

    #[test]
    fn an_asset_that_is_no_image_and_none_give_nothing() {
        let options = ImageOptions::default();

        assert_eq!(
            image_markup(&json!({ "kind": "document", "url": "/a.pdf" }), &options),
            ""
        );
        assert_eq!(image_markup(&Json::Null, &options), "");
    }

    #[test]
    fn an_image_without_a_size_leaves_out_width_and_height() {
        let asset =
            json!({ "kind": "image", "url": "/x.svg", "width": null, "height": null, "alt": "" });

        assert_eq!(
            image_markup(&asset, &ImageOptions::default()),
            "<img src=\"/x.svg\" alt=\"\" loading=\"lazy\">"
        );
    }

    #[test]
    fn link_attributes_escape_the_href_and_open_a_new_tab() {
        assert_eq!(
            link_attrs(&json!({ "href": "/a?b=1&c=\"2\"", "new_tab": false })),
            "href=\"/a?b=1&amp;c=&quot;2&quot;\""
        );
        assert_eq!(
            link_attrs(&json!({ "href": "https://example.com", "new_tab": true })),
            "href=\"https://example.com\" target=\"_blank\" rel=\"noopener noreferrer\""
        );
        assert_eq!(link_attrs(&Json::Null), "");
    }

    #[test]
    fn block_attributes_need_a_uid_and_a_type() {
        assert_eq!(
            block_attrs(&json!({ "_uid": "u<1>", "_type": "quote" })),
            "data-oxleaf-uid=\"u&lt;1&gt;\" data-oxleaf-block=\"quote\""
        );
        assert_eq!(block_attrs(&json!({ "_type": "quote" })), "");
    }
}
