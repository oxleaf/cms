//! Merge a recent resolution into a write at known embeds only: embed fields and the `embed` nodes
//! of rich text. Other objects, including arbitrary JSON, are never interpreted as video URLs.

use std::collections::{BTreeMap, BTreeSet};

use laravel::cache;
use serde_json::{Value, json};

use super::{CopyEmbedPoster, Snapshot, cache_key};
use crate::action::{ActionCx, Error, Handle};
use crate::auth::Capability;
use crate::id::LeafId;
use crate::schema::document::rich_text;
use crate::schema::embed::{Parsed, parse};
use crate::schema::{FieldPath, Fields, PosterSource};

/// The members a write may change. Everything else about a video comes from its resolution.
const WRITABLE: [&str; 5] = ["url", "start", "title", "caption", "poster"];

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
        let videos: BTreeSet<String> = paths
            .iter()
            .filter_map(|path| at(input, path))
            .flat_map(embeds)
            .filter_map(video_of)
            .map(|video| cache_key(&video))
            .collect();
        if videos.is_empty() {
            return Ok(());
        }
        // An unavailable cache leaves the same offline defaults as an unresolved video.
        let results: Vec<Option<Snapshot>> = cache::many(videos.iter()).await.unwrap_or_default();
        let snapshots: BTreeMap<String, Snapshot> = videos
            .into_iter()
            .zip(results)
            .filter_map(|(key, snapshot)| Some((key, snapshot?)))
            .collect();
        for path in paths {
            let before = stored
                .and_then(|fields| at(fields, path))
                .map(embeds)
                .unwrap_or_default();
            for raw in at_mut(input, path).map(embeds_mut).unwrap_or_default() {
                let Some(video) = video_of(raw) else {
                    continue;
                };
                let key = cache_key(&video);
                let previous = previous_of(raw, &video, &before);
                if let Some(fetched_at) = prepare_value(raw, &video, previous, snapshots.get(&key))?
                {
                    let paths = self.0.entry((key, fetched_at)).or_default();
                    if !paths.contains(path) {
                        paths.push(path.clone());
                    }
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

/// The embeds a field's value holds: the value of an embed field, or the attributes of the `embed`
/// nodes of a rich text. An object with a `url` is an embed, whatever else it holds.
pub(super) fn embeds(value: &Value) -> Vec<&Value> {
    if is_rich_text(value) {
        rich_text::embeds(value)
    } else {
        vec![value]
    }
}

pub(super) fn embeds_mut(value: &mut Value) -> Vec<&mut Value> {
    if is_rich_text(value) {
        rich_text::embeds_mut(value)
    } else {
        vec![value]
    }
}

fn is_rich_text(value: &Value) -> bool {
    value.get("url").is_none() && value.get("type").and_then(Value::as_str) == Some("doc")
}

pub(super) fn video_of(embed: &Value) -> Option<Parsed> {
    embed.get("url").and_then(Value::as_str).and_then(parse)
}

/// The stored value of the same video. A rich text can hold a video twice: the one that the write
/// repeats comes first, then the one with the same metadata.
fn previous_of<'v>(raw: &Value, video: &Parsed, stored: &[&'v Value]) -> Option<&'v Value> {
    let url = video.url();
    let same_video = || stored.iter().copied().filter(|old| old["url"] == url);
    same_video()
        .find(|old| *old == raw)
        .or_else(|| same_video().find(|old| old["fetched_at"] == raw["fetched_at"]))
        .or_else(|| same_video().next())
}

/// A repeated read form can carry unchanged server members. Only the [`WRITABLE`] ones can change.
/// In particular, changing the URL cannot carry over an old video's data. `fetched_at` says which
/// metadata the write is based on: the stored one stays when the write repeats it, and any other
/// write takes the latest resolution.
fn prepare_value(
    raw: &mut Value,
    video: &Parsed,
    previous: Option<&Value>,
    snapshot: Option<&Snapshot>,
) -> Result<Option<String>, Error> {
    if previous == Some(raw) {
        return Ok(None);
    }
    let Some(object) = raw.as_object() else {
        return Ok(None);
    };
    for (name, value) in object {
        if !WRITABLE.contains(&name.as_str())
            && name != "fetched_at"
            && previous.and_then(|old| old.get(name)) != Some(value)
        {
            return Err(Error::invalid_input(
                "/fields",
                "read_only",
                "Write only the video url, start, title, caption and poster.",
            ));
        }
    }
    let repeats = previous
        .map(|old| &old["fetched_at"])
        .is_some_and(|at| !at.is_null() && object.get("fetched_at") == Some(at));
    let snapshot = snapshot.filter(|_| !repeats);
    let old = previous.and_then(|old| crate::schema::document::read::embed(old).flatten());
    let mut value = snapshot
        .map(|snapshot| snapshot.value(video).write())
        .or_else(|| previous.cloned())
        .unwrap_or_else(|| json!({}));
    value["url"] = object["url"].clone();
    if let Some(stored) = &old {
        value["caption"] = json!(stored.caption);
        value["title"] = json!(stored.title);
    }
    for name in ["title", "caption"] {
        if let Some(given) = object.get(name) {
            value[name] = given.clone();
        }
    }
    // A start in the URL wins over a repeated one, not over another one.
    let given = object.get("start").filter(|start| {
        video.start.is_none() || previous.and_then(|v| v.get("start")) != Some(start)
    });
    value["start"] = given.cloned().unwrap_or_else(|| {
        let stored = old.as_ref().and_then(|stored| stored.start);
        json!(video.start.or(stored))
    });

    let stored_poster = old.and_then(|stored| stored.poster);
    let copied = snapshot.and_then(|snapshot| snapshot.poster);
    let given = object.get("poster");
    match given {
        Some(poster) if !poster.is_null() => value["poster"] = poster.clone(),
        // Without a poster of its own the video has the provider's; `null` drops a custom one.
        _ => {
            let kept = stored_poster.filter(|poster| match poster.source {
                PosterSource::Custom => given.is_none(),
                PosterSource::Provider => copied.is_none(),
            });
            if let Some(kept) = kept {
                value["poster"] = json!(kept);
            } else if copied.is_none() {
                value["poster"] = Value::Null;
            }
        }
    }
    let poster = &value["poster"];
    // A copy of another item's video brings its provider poster along: nothing to import.
    let has_own = !poster.is_null() && (poster["source"] != "provider" || previous.is_none());
    let pending = snapshot.filter(|snapshot| {
        !has_own
            && copied.is_none()
            && snapshot
                .info
                .as_ref()
                .is_some_and(|info| video.provider == "youtube" || info.thumbnail.is_some())
    });
    *raw = value;
    Ok(pending.map(|snapshot| crate::time::wire(snapshot.fetched_at)))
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
