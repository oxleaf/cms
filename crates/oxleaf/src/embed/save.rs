//! Merge a recent resolution into a write at known embed fields only. Other objects,
//! including rich text and arbitrary JSON, are never interpreted as video URLs.

use std::collections::BTreeMap;

use laravel::cache;
use serde_json::{Value, json};

use super::{CopyEmbedPoster, Snapshot, cache_key};
use crate::action::{ActionCx, Error, Handle};
use crate::auth::Capability;
use crate::id::LeafId;
use crate::schema::{FieldPath, Fields, PosterSource, embed::parse};

/// One copy per video in a draft, even if several blocks use it.
#[derive(Default)]
pub(crate) struct Posters(BTreeMap<(String, String), Vec<FieldPath>>);

impl Posters {
    pub(crate) async fn prepare(
        &mut self,
        input: &mut Fields,
        stored: Option<&Fields>,
        paths: &[FieldPath],
    ) -> Result<(), Error> {
        let mut videos = BTreeMap::new();
        for path in paths {
            let Some(value) = at(input, path) else {
                continue;
            };
            if let Some(video) = value.get("url").and_then(Value::as_str).and_then(parse) {
                videos
                    .entry(cache_key(&video))
                    .or_insert_with(Vec::new)
                    .push(path);
            }
        }
        if videos.is_empty() {
            return Ok(());
        }
        // An unavailable cache leaves the same offline defaults as an unresolved video.
        let results: Vec<Option<Snapshot>> = cache::many(videos.keys()).await.unwrap_or_default();
        for (index, (key, paths)) in videos.into_iter().enumerate() {
            let snapshot = results.get(index).and_then(Option::as_ref);
            for path in paths {
                let previous = stored.and_then(|fields| at(fields, path));
                let Some(raw) = at_mut(input, path) else {
                    continue;
                };
                if let Some(fetched_at) = prepare_value(raw, previous, snapshot)? {
                    self.0
                        .entry((key.clone(), fetched_at))
                        .or_default()
                        .push(path.clone());
                }
            }
        }
        Ok(())
    }

    pub(crate) async fn dispatch_after_commit(
        self,
        cx: &mut ActionCx<'_>,
        leaf: LeafId,
        site: &Handle,
    ) -> Result<(), Error> {
        if self.0.is_empty() {
            return Ok(());
        }
        match cx
            .access()
            .capability(cx.principal(), Capability::AssetsUpload, None)
            .await
        {
            Ok(()) => {}
            Err(error) if error.kind == crate::ErrorKind::PermissionDenied => return Ok(()),
            Err(error) => return Err(error),
        }
        let actor = *cx.principal().actor();
        let source = cx.principal().source();
        let site = site.clone();
        cx.tx().after_commit(move || async move {
            let config = laravel::config();
            let queue = &config.queue;
            let synchronous = queue.connections.get(&queue.default)
                .is_some_and(|connection| connection.driver() == "sync");
            for ((key, fetched_at), paths) in self.0 {
                let job = CopyEmbedPoster {
                    leaf,
                    site: site.clone(),
                    actor,
                    source,
                    paths,
                    key,
                    fetched_at,
                };
                let dispatch = job.dispatch();
                // Even a site using sync for transforms must keep remote I/O off the save path.
                let dispatch = if synchronous {
                    dispatch.on_connection("database")
                } else {
                    dispatch
                };
                if dispatch.await.is_err() {
                    tracing::warn!(target: "oxleaf", "Could not queue the video poster of {leaf}.");
                }
            }
            Ok(())
        }).await.map_err(Error::from)
    }
}

/// A repeated read form can carry unchanged server members. Only the URL, title and
/// poster are writable. In particular, changing the URL cannot carry over an old video's data.
fn prepare_value(
    raw: &mut Value,
    previous: Option<&Value>,
    snapshot: Option<&Snapshot>,
) -> Result<Option<String>, Error> {
    if previous == Some(raw) {
        return Ok(None);
    }
    let Some(video) = raw.get("url").and_then(Value::as_str).and_then(parse) else {
        return Ok(None);
    };
    let previous = previous.filter(|old| old["url"] == video.url());
    let Some(object) = raw.as_object() else {
        return Ok(None);
    };
    for (name, value) in object {
        if !matches!(name.as_str(), "url" | "title" | "poster")
            && previous.and_then(|v| v.get(name)) != Some(value)
        {
            return Err(Error::invalid_input(
                "/fields",
                "read_only",
                "Write only the video url, title and poster.",
            ));
        }
    }
    let old = previous.and_then(|v| crate::schema::document::read::embed(v).flatten());
    let info = snapshot.and_then(|s| s.info.as_ref());
    let mut value = snapshot
        .map(|s| s.value(&video).write())
        .or_else(|| previous.cloned())
        .unwrap_or_else(|| json!({}));
    value["url"] = object["url"].clone();
    if let Some(stored) = &old {
        value["caption"] = json!(stored.caption);
        value["start"] = json!(video.start.or(stored.start));
        value["title"] = json!(stored.title);
    }
    if let Some(title) = object.get("title") {
        value["title"] = title.clone();
    }
    let old_poster = old.and_then(|v| v.poster);
    let custom = old_poster.filter(|p| p.source == PosterSource::Custom);
    let copied = snapshot.and_then(|s| s.poster);
    let supplied = object.get("poster");
    match supplied {
        Some(poster) if poster.get("source").and_then(Value::as_str) == Some("provider") => {
            let trusted = crate::schema::document::references::poster_input(poster)
                .is_some_and(|p| Some(p) == old_poster || Some(p.asset) == copied);
            if !trusted {
                return Err(Error::invalid_input(
                    "/fields",
                    "read_only",
                    "Use an image asset ID for a custom poster.",
                ));
            }
            // The import applies only the new local reference. A second editor may
            // have refreshed the provider metadata since this particular draft was saved.
            if let Some(old) = previous
                && old.get("poster") != Some(poster)
            {
                value = old.clone();
            }
            value["poster"] = poster.clone();
        }
        Some(poster) => value["poster"] = poster.clone(),
        None if custom.is_some() => value["poster"] = json!(custom),
        None if copied.is_none() => value["poster"] = json!(old_poster),
        None => {}
    }
    let has_custom = !value["poster"].is_null() && value["poster"]["source"] != "provider";
    let pending = snapshot.filter(|_| {
        !has_custom
            && copied.is_none()
            && info.is_some_and(|v| video.provider == "youtube" || v.thumbnail.is_some())
    });
    *raw = value;
    Ok(pending.map(|s| crate::time::wire(s.fetched_at)))
}

/// A block or list item is located by UID, so reordering it never retargets a job.
pub(super) fn at<'a>(fields: &'a Fields, path: &FieldPath) -> Option<&'a Value> {
    let mut segments = path.segments();
    let mut value = fields.get(segments.next()?)?;
    for segment in segments {
        value = match value {
            Value::Array(items) => items.iter().find(|item| matches_uid(item, segment))?,
            _ => value.get(segment)?,
        };
    }
    Some(value)
}

pub(super) fn at_mut<'a>(fields: &'a mut Fields, path: &FieldPath) -> Option<&'a mut Value> {
    let mut segments = path.segments();
    let mut value = fields.get_mut(segments.next()?)?;
    for segment in segments {
        value = match value {
            Value::Array(items) => items.iter_mut().find(|item| matches_uid(item, segment))?,
            _ => value.get_mut(segment)?,
        };
    }
    Some(value)
}

fn matches_uid(item: &Value, uid: &str) -> bool {
    item.get("_uid")
        .and_then(Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case(uid))
}
