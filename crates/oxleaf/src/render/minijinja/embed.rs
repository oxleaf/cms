//! `oxleaf_embed`: the player of an embed field without JavaScript.
//!
//! The player's frame starts with a document of its own (`srcdoc`): the poster, the title and a
//! play button, all of it one link to the provider's player. Nothing contacts the provider until
//! the visitor follows the link, which then loads inside the same frame.

use serde_json::{Value as Json, json};

use super::helpers::{ImageOptions, escape, image_markup, push_attr};
use crate::delivery::{UrlPolicy, sanitize_url};
use crate::schema::embed::{MAX_START, PLAYER_ORIGINS, Parsed, canonical_url, parse};

/// What the player may do. `embedMarkup` of `@oxleaf/core` has the same list.
const ALLOW: [&str; 4] = [
    "autoplay",
    "encrypted-media",
    "fullscreen",
    "picture-in-picture",
];

/// YouTube's player refuses to play without a referrer, also on a page that sends none.
const REFERRER_POLICY: &str = "strict-origin-when-cross-origin";

const FRAME_STYLE: &str = "position:absolute;inset:0;width:100%;height:100%;border:0";

/// The play button, drawn as in the Vue and React players.
const PLAY_ICON: &str = "<svg viewBox=\"0 0 68 48\" width=\"68\" height=\"48\" \
    aria-hidden=\"true\"><rect width=\"68\" height=\"48\" rx=\"12\" fill=\"rgba(0,0,0,.75)\"/>\
    <path d=\"M27 14v20l18-10z\" fill=\"#fff\"/></svg>";

/// The page's style sheet does not reach into the frame, so its document brings its own.
const STYLE: &str = "a{position:absolute;inset:0;display:grid;place-items:center;overflow:hidden;\
    background:#000;color:#fff;font:1rem/1.5 system-ui,sans-serif;text-decoration:none;\
    outline-offset:-4px}\
    img{position:absolute;inset:0;width:100%;height:100%;object-fit:cover}\
    svg{position:relative}\
    span{position:absolute;inset:0 0 auto;padding:.5rem 1rem;background:rgba(0,0,0,.75)}";

/// What `oxleaf_embed` was asked for.
#[derive(Debug, Default)]
pub(super) struct EmbedOptions {
    /// The poster's transform.
    pub(super) transform: Option<String>,
    /// The poster's `sizes`.
    pub(super) sizes: Option<String>,
    /// The class of the wrapper.
    pub(super) class: Option<String>,
    /// Where play leads instead of the player, for a visitor who has not consented yet.
    pub(super) consent_url: Option<String>,
    /// The nonce of the page's Content Security Policy, for the frame's style sheet.
    pub(super) nonce: Option<String>,
}

/// The player of an embed value; the empty string for one that names no video.
pub(super) fn embed_markup(embed: &Json, options: &EmbedOptions) -> String {
    let Some(video) = video(embed) else {
        return String::new();
    };
    let title = match embed.get("title").and_then(Json::as_str).map(str::trim) {
        Some(title) if !title.is_empty() => title,
        // Only a draft can be without a title.
        _ if video.provider == "vimeo" => "Vimeo",
        _ => "YouTube",
    };

    let mut html = String::from("<div");
    if let Some(class) = &options.class {
        push_attr(&mut html, "class", class);
    }
    push_attr(&mut html, "data-oxleaf-embed", video.provider);
    push_attr(
        &mut html,
        "style",
        &format!("position:relative;aspect-ratio:{}", aspect_ratio(embed)),
    );
    html.push_str("><iframe");
    push_attr(
        &mut html,
        "srcdoc",
        &facade(embed, &player_url(&video), title, options),
    );
    push_attr(&mut html, "title", title);
    // With a consent URL the player never loads in this frame.
    if options.consent_url.is_none() {
        push_attr(&mut html, "allow", &allow(video.provider));
    }
    push_attr(&mut html, "referrerpolicy", REFERRER_POLICY);
    push_attr(&mut html, "style", FRAME_STYLE);
    html.push_str(" allowfullscreen></iframe></div>");
    html
}

/// The frame's permissions, for the player's origin by name: without one they would go to the page
/// itself, whose document (`srcdoc`) the frame starts with, and end when the player loads.
fn allow(provider: &str) -> String {
    let origin = player_origin(provider);
    ALLOW
        .map(|feature| format!("{feature} {origin}"))
        .join("; ")
}

fn player_origin(provider: &str) -> &'static str {
    let [youtube, vimeo] = PLAYER_ORIGINS;
    if provider == "vimeo" { vimeo } else { youtube }
}

/// The document the frame starts with.
fn facade(embed: &Json, player: &str, title: &str, options: &EmbedOptions) -> String {
    let mut html = String::from("<!DOCTYPE html><title>");
    html.push_str(&escape(title));
    html.push_str("</title><style");
    if let Some(nonce) = &options.nonce {
        push_attr(&mut html, "nonce", nonce);
    }
    html.push('>');
    html.push_str(STYLE);
    html.push_str("</style><a");
    match &options.consent_url {
        // A refused URL leaves a link that leads nowhere, never one to the provider.
        Some(url) => {
            if let Some(url) = sanitize_url(url, UrlPolicy::Link) {
                push_attr(&mut html, "href", &url);
                push_attr(&mut html, "target", "_top");
            }
        }
        None => {
            push_attr(&mut html, "href", player);
            push_attr(&mut html, "referrerpolicy", REFERRER_POLICY);
        }
    }
    html.push('>');
    html.push_str(&poster(embed, options));
    html.push_str(PLAY_ICON);
    html.push_str("<span>");
    html.push_str(&escape(title));
    html.push_str("</span></a>");
    html
}

/// The poster's image markup. Its `alt` is empty, because the title names the link.
fn poster(embed: &Json, options: &EmbedOptions) -> String {
    let Some(Json::Object(poster)) = embed.get("poster") else {
        return String::new();
    };
    let mut poster = poster.clone();
    poster.insert("alt".to_owned(), json!(""));
    image_markup(
        &Json::Object(poster),
        &ImageOptions {
            transform: options.transform.clone(),
            sizes: options.sizes.clone(),
            ..ImageOptions::default()
        },
    )
}

/// The video an embed value names, read again from its members: a template can pass a value that
/// no save has checked.
fn video(embed: &Json) -> Option<Parsed> {
    let member = |name: &str| embed.get(name).and_then(Json::as_str);
    let (provider, id, hash) = (member("provider")?, member("id")?, member("hash"));
    let mut video = parse(&canonical_url(provider, id, hash))?;
    // Parsing drops what follows a `?` or `#`, so each member must come back whole.
    let hash = hash
        .filter(|hash| provider == "vimeo" && !hash.is_empty())
        .map(str::to_ascii_lowercase);
    if video.provider != provider || video.id != id || video.hash != hash {
        return None;
    }
    video.start = embed
        .get("start")
        .and_then(Json::as_u64)
        .and_then(|start| u32::try_from(start).ok())
        .filter(|start| (1..=MAX_START).contains(start));
    Some(video)
}

/// The URL of the provider's player, which starts by itself: the visitor has pressed play.
/// `embedMarkup` of `@oxleaf/core` builds the same one.
fn player_url(video: &Parsed) -> String {
    let origin = player_origin(video.provider);
    let id = &video.id;
    if video.provider == "vimeo" {
        let hash = video
            .hash
            .as_ref()
            .map(|hash| format!("h={hash}&"))
            .unwrap_or_default();
        let start = video
            .start
            .map(|start| format!("#t={start}s"))
            .unwrap_or_default();
        format!("{origin}/video/{id}?{hash}autoplay=1&dnt=1{start}")
    } else {
        let start = video
            .start
            .map(|start| format!("&start={start}"))
            .unwrap_or_default();
        format!("{origin}/embed/{id}?autoplay=1{start}")
    }
}

/// `width/height` when it is one, else `16/9`.
fn aspect_ratio(embed: &Json) -> &str {
    let side = |text: &str| {
        (1..=5).contains(&text.len())
            && !text.starts_with('0')
            && text.bytes().all(|byte| byte.is_ascii_digit())
    };
    embed
        .get("aspect_ratio")
        .and_then(Json::as_str)
        .filter(|ratio| {
            ratio
                .split_once('/')
                .is_some_and(|(width, height)| side(width) && side(height))
        })
        .unwrap_or("16/9")
}
