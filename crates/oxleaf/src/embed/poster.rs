//! Copy a provider thumbnail into the ordinary image pipeline. Never queue a raw
//! URL, a Vimeo hash, a draft or provider HTML.

use laravel::cache;
use laravel::queue::{Queueable, job};
use laravel::storage::Bytes;
use url::Url;

use super::http::{Endpoint, Failure};
use super::save::{at, at_mut, embeds, embeds_mut, video_of};
use super::{SNAPSHOT_TTL, Snapshot, cache_key, snapshot_lock};
use crate::action::{Actor, Dispatcher, Error, ErrorKind, Handle, Principal, ReadRegistry, Source};
use crate::asset::{CreateAsset, stage_upload};
use crate::auth::{Access, Capability};
use crate::editorial::{LeafGet, UpdateLeaf};
use crate::id::LeafId;
use crate::schema::embed::Parsed;
use crate::schema::{FieldPath, Fields};

/// The saved video and its fields. The worker reauthorizes the original actor, re-reads
/// the draft, and only writes back to the same video without a custom poster.
#[derive(Clone, Debug, Queueable)]
pub struct CopyEmbedPoster {
    pub(super) leaf: LeafId,
    pub(super) site: Handle,
    pub(super) actor: Actor,
    pub(super) source: Source,
    pub(super) paths: Vec<FieldPath>,
    pub(super) key: String,
    pub(super) fetched_at: String,
}

#[job(name = "oxleaf.embed.poster", tries = 3)]
impl CopyEmbedPoster {
    async fn handle(self) -> laravel::Result<()> {
        let lock = snapshot_lock(&self.key)
            .map_err(|_| laravel::Error::msg("Could not lock the video metadata."))?;
        let completed = lock
            .get(async || match self.copy().await {
                Ok(()) => Ok(()),
                Err(error)
                    if matches!(
                        error.kind,
                        ErrorKind::PermissionDenied
                            | ErrorKind::Unauthenticated
                            | ErrorKind::NotFound
                            | ErrorKind::Trashed
                    ) =>
                {
                    Ok(())
                }
                Err(_) => Err(laravel::Error::msg("Could not copy the video poster.")),
            })
            .await?;
        completed.ok_or_else(|| laravel::Error::msg("Another worker is copying this video poster."))
    }
}

impl CopyEmbedPoster {
    /// The video of an embed that this poster is for: the same video with the same metadata and
    /// without a custom poster.
    fn waiting(&self, embed: &serde_json::Value) -> Option<Parsed> {
        let video = video_of(embed)?;
        let waits = embed["poster"]["source"] != "custom"
            && embed["fetched_at"] == self.fetched_at
            && cache_key(&video) == self.key;
        waits.then_some(video)
    }

    async fn copy(&self) -> Result<(), Error> {
        let principal = match (self.actor, self.source) {
            (Actor::User { user }, Source::Admin) => Principal::admin(user),
            (Actor::User { user }, Source::Cli) => Principal::cli_user(user),
            (Actor::Token { token, owner }, Source::Cli) => Principal::cli_token(token, owner),
            (Actor::Token { token, owner }, Source::Mcp) => Principal::mcp(token, owner),
            (Actor::System, Source::Cli) => Principal::system_cli(),
            _ => return Ok(()),
        };
        let reads = laravel::resolve::<ReadRegistry>()
            .await
            .map_err(Error::framework)?;
        let current = reads
            .run(
                &principal,
                LeafGet {
                    leaf: self.leaf,
                    site: self.site.clone(),
                    variant: Default::default(),
                },
            )
            .await?;
        let (Some(fields), Some(version)) = (current.fields, current.version) else {
            return Ok(());
        };
        let Some(mut snapshot): Option<Snapshot> =
            cache::get(&self.key).await.map_err(Error::framework)?
        else {
            return Ok(());
        };
        let mut matched = Vec::new();
        let mut target = None;
        for path in &self.paths {
            let found = at(&fields, path)
                .map(embeds)
                .unwrap_or_default()
                .into_iter()
                .find_map(|embed| self.waiting(embed));
            if found.is_some() {
                matched.push(path);
                target = found;
            }
        }
        let Some(video) = target else { return Ok(()) };
        let access = laravel::resolve::<Access>()
            .await
            .map_err(Error::framework)?;
        access
            .update(&principal, self.leaf, &self.site, false)
            .await?;
        access
            .capability(&principal, Capability::AssetsUpload, None)
            .await?;
        let dispatcher = laravel::resolve::<Dispatcher>()
            .await
            .map_err(Error::framework)?;
        if snapshot.poster.is_none() {
            let Some(info) = &snapshot.info else {
                return Ok(());
            };
            let Some(image) = download(&video, info.thumbnail.as_deref()).await? else {
                return Ok(());
            };
            // No HTML, SVG or other active content can become a poster, even on a site
            // that accepts those file types for ordinary uploads.
            let extension = match image::guess_format(&image) {
                Ok(image::ImageFormat::Jpeg) => "jpg",
                Ok(image::ImageFormat::Png) => "png",
                Ok(image::ImageFormat::WebP) => "webp",
                _ => return Ok(()),
            };
            let name = format!("{}-{}.{}", video.provider, video.id, extension);
            let upload = stage_upload(&principal, &name, "", Bytes::from(image)).await?;
            let created = dispatcher
                .dispatch(&principal, CreateAsset { upload })
                .await?;
            snapshot.poster = Some(created.asset.asset.id);
            cache::put(&self.key, &snapshot, SNAPSHOT_TTL)
                .await
                .map_err(Error::framework)?;
        }
        let asset = snapshot.poster.ok_or_else(Error::internal)?;
        let mut input = Fields::new();
        for path in matched {
            let top = path.segments().next().ok_or_else(Error::internal)?;
            input.entry(top).or_insert_with(|| fields[top].clone());
            let value = at_mut(&mut input, path).ok_or_else(Error::internal)?;
            for embed in embeds_mut(value) {
                if self.waiting(embed).is_some() {
                    embed["poster"] = serde_json::json!({"asset": asset, "source": "provider"});
                }
            }
        }
        // Use the ordinary draft action. A concurrent edit wins the version check.
        dispatcher
            .dispatch(
                &principal,
                UpdateLeaf {
                    leaf: self.leaf,
                    site: self.site.clone(),
                    base_version: version,
                    fields: Some(input),
                    slug: None,
                    autosave_run: None,
                },
            )
            .await?;
        Ok(())
    }
}

async fn download(video: &Parsed, thumbnail: Option<&str>) -> Result<Option<Vec<u8>>, Error> {
    let result = if video.provider == "youtube" {
        let url = |quality: &str| {
            Url::parse(&format!(
                "https://i.ytimg.com/vi/{}/{quality}.jpg",
                video.id
            ))
            .map_err(|_| Error::internal())
        };
        match Endpoint::YouTubePoster.get(url("maxresdefault")?).await {
            Err(Failure::Status(404 | 410)) => Endpoint::YouTubePoster.get(url("hqdefault")?).await,
            other => other,
        }
    } else {
        let Some(url) = thumbnail.and_then(|v| Url::parse(v).ok()) else {
            return Ok(None);
        };
        Endpoint::VimeoPoster.get(url).await
    };
    match result {
        Ok(image) => Ok(Some(image)),
        Err(Failure::Destination | Failure::TooLarge | Failure::Status(400..=499)) => Ok(None),
        Err(_) => Err(super::unavailable()),
    }
}
