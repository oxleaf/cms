//! The seed writer: how a seed writes its content, below the dispatcher, through the functions the
//! owning modules provide for it.
//!
//! ```ignore
//! use oxleaf::testing::seed::By;
//!
//! let mut seed = app.seed();
//! seed.at("2026-11-10T09:00:00Z");
//! seed.leaf("leaf.lab.a", "note", None, "lab-en", "a", json!({ "title": "A" }), By::User("user.uma")).await;
//! seed.publish("leaf.lab.a", "lab-en", By::User("user.uma")).await;
//! ```
//!
//! Every name a seed passes is a symbolic name: the writer derives its UUID with [`fixture_id`] and
//! remembers it, so [`TestApp::id`](super::TestApp::id) knows it. Inside `fields`, a string
//! `"@id:<name>"` becomes the UUID of that name.
//!
//! Each call is one transaction of its own and stores what the action it stands for stores: the
//! same documents, versions, revisions with their events and details, revision pointers, actors,
//! sources and times. A seed of the crate may open a batch, in which the calls share one
//! transaction and store the same rows. A call that cannot be stored panics: a seed that does not
//! fit the app is a broken test.
//!
//! The storage-level calls are `at`, `source`, `leaf`, `localize`, `save`, `publish` and
//! `trash_leaf`. Their revisions go through the function behind
//! `oxleaf::editorial::record_revision`, with the seed's fixed revision ids, which points the
//! working draft to each; the writer itself points only the live version and the scheduled
//! snapshot. `user`, `invitation` and `ui_state` write through `oxleaf::auth::provision` and
//! the auth module's store, `audit` through `AuditLog::append`, and `token` through
//! `oxleaf::auth::provision::token`, `folder` and `asset` through the asset library
//! (`oxleaf::asset::import`), `schedule` through the schedule store, and `redirect` through the
//! redirect store.
//!
//! A stamp names its actor with the name `oxleaf_users` holds for the user; a token actor with the
//! name the token store holds for the token and the name of its owner. A user without a row (a
//! test schema that seeds as a user of the UX fixture without provisioning it) is named from the
//! table of the UX fixture's people, and so is the content agent without a token row.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use laravel::time::Timestamp;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::fixture_id;
use super::users::{self, KnownUser, SeedUser};
use crate::action::Source;
use crate::audit::{
    ActorKind, ActorRef, AuditCode, AuditLog, AuditTargetDraft, NewAuditEntry, TargetKind,
};
use crate::auth::provision::{self, ProvisionToken};
use crate::auth::{TokenScopes, UserStatus};
use crate::clock::TestClock;
use crate::delivery::redirects::store as redirect_store;
use crate::delivery::redirects::{Redirect, RedirectOrigin, RedirectStatus, RedirectTarget};
use crate::editorial::RevisionEvent;
use crate::editorial::revision::{self, Pointers, Record};
use crate::editorial::schedule::store::{self as schedule_store, NewSchedule};
use crate::id::{AssetId, LeafId, RedirectId, RevisionId, TokenId, UserId};
use crate::schema::{ApplyError, AssetFacts, Fields, LeafFacts, RefLookup, SchemaDescription};
use crate::site::SiteRegistry;
use crate::storage::{
    DocKind, Document, DraftWrite, NewLeaf, NewLocalization, ParentRef, PublishFrom, Stamp,
    StampActor, StampNames, StampSource, Storage, StorageRead as _, Tx, Variant,
};

/// A boxed future that can move between threads: what the load function of a registered seed
/// returns.
pub type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// The load function of a seed an app registers: it writes the whole seed through the writer.
pub type LoadSeed = for<'a> fn(SeedWriter<'a>) -> BoxFuture<'a, ()>;

/// A seed an app registered with [`register`]: `oxleaf:fixture:load <name>` loads it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RegisteredSeed {
    pub(crate) name: &'static str,
    pub(crate) now: Timestamp,
    pub(crate) load: LoadSeed,
}

/// The seeds the app's registration registered, in registration order: a service of every app
/// in test mode.
#[derive(Clone, Debug, Default)]
pub(crate) struct AppSeeds(pub(crate) Vec<RegisteredSeed>);

impl AppSeeds {
    /// The registered seed of this name.
    pub(crate) fn get(&self, name: &str) -> Option<RegisteredSeed> {
        self.0.iter().find(|seed| seed.name == name).copied()
    }
}

/// Registers a seed that lives outside the crate, so `oxleaf:fixture:load <name>` loads it into
/// the app's empty database: `load` writes its content through the writer, which starts with the
/// clock at its first write's time and leaves it at `now` when `load` returns. Call it from the
/// app's `configure`, behind `#[cfg(feature = "testing")]`:
///
/// ```ignore
/// #[cfg(feature = "testing")]
/// oxleaf::testing::seed::register(ox, "site-c", oxleaf::testing::FIXTURE_NOW, crate::seed::load);
/// ```
///
/// # Panics
///
/// Panics when `now` is not an RFC 3339 time, when `name` is `ux` or `bench-10k` (the seeds of
/// the crate), and when the registration has a seed of that name already.
pub fn register(ox: &mut crate::Oxleaf, name: &'static str, now: &'static str, load: LoadSeed) {
    assert!(
        super::Fixture::from_name(name).is_none(),
        "seed: {name} is a seed of the crate"
    );
    assert!(
        ox.seeds.iter().all(|seed| seed.name != name),
        "seed: {name} is registered twice"
    );
    ox.seeds.push(RegisteredSeed {
        name,
        now: parse_time(now),
        load,
    });
}

/// Who a seed call is made by: a symbolic name, `"user.ada"` or `"token.contentAgent"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// A user, by its symbolic name: `By::User("user.uma")`.
    User(&'static str),
    /// An agent token, by its symbolic name: `By::Token("token.contentAgent")`.
    Token(&'static str),
    /// The `system` actor.
    System,
}

/// Who a write is made by, as a symbolic name of any lifetime: what [`By`] names, and the actor
/// of an audit entry.
#[derive(Clone, Copy, Debug)]
enum Who<'n> {
    User(&'n str),
    Token(&'n str),
    System,
}

impl From<By> for Who<'static> {
    fn from(by: By) -> Self {
        match by {
            By::User(user) => Who::User(user),
            By::Token(token) => Who::Token(token),
            By::System => Who::System,
        }
    }
}

impl<'n> Who<'n> {
    /// The actor of a symbolic name: a token for `token.*`, else a user.
    fn of(name: &'n str) -> Self {
        if name.starts_with("token.") {
            Who::Token(name)
        } else {
            Who::User(name)
        }
    }
}

/// What an app knows by name: the symbolic names of its seed and of what tests seeded, with
/// their UUIDs, the users a test acts as, and the tokens a test acts as by symbolic name.
#[derive(Clone, Debug, Default)]
pub(crate) struct Known {
    pub(crate) names: BTreeMap<String, Uuid>,
    pub(crate) users: Vec<KnownUser>,
    pub(crate) tokens: BTreeMap<String, KnownToken>,
}

/// A token an app knows by its symbolic name (`token.contentAgent`): its identifier and its
/// owner's, so `TestApp::as_token` builds the principal without a read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KnownToken {
    pub(crate) id: Uuid,
    pub(crate) owner: Uuid,
}

impl Known {
    /// Remembers a user under its identifier, replacing what was known of that identifier.
    pub(crate) fn know_user(&mut self, id: Uuid, user: &SeedUser) {
        self.users.retain(|known| known.id != id);
        self.users.push(KnownUser {
            id,
            name: user.name.to_owned(),
            email: user.email.to_owned(),
        });
    }
}

/// What a seed remembered, shared with the app it seeds.
pub(crate) type Names = Mutex<Known>;

/// Writes a seed into an app. Get one with [`TestApp::seed`](super::TestApp::seed).
pub struct SeedWriter<'a> {
    /// Where the writes go; `None` when the writer only learns the names of a seed.
    target: Option<Target<'a>>,
    names: &'a Names,
    source: StampSource,
    /// The number of revisions of each localization this writer created, for a writer without
    /// a target (it cannot ask the storage).
    revisions: HashMap<(Uuid, String), u32>,
    /// Whether a batch is open: the calls write into one shared transaction until
    /// [`commit_batch`](Self::commit_batch).
    batching: bool,
    /// The shared transaction of the open batch, from its first call on; a call holds it while it
    /// writes.
    pending: Option<Tx>,
}

/// The app a seed is written into.
pub(crate) struct Target<'a> {
    pub(crate) storage: Arc<dyn Storage>,
    pub(crate) clock: &'a TestClock,
    /// The kit's application, whose framework clock moves with the test clock; `None` in a served
    /// process, which cannot move it.
    pub(crate) app: Option<&'a laravel::Application>,
    pub(crate) schema: Arc<SchemaDescription>,
    pub(crate) sites: Arc<SiteRegistry>,
    pub(crate) audit: Arc<AuditLog>,
}

/// A reference lookup that knows no target: a seed's references are stored as given ("a target the
/// lookup does not know is not a problem here").
struct KnowsNothing;

impl RefLookup for KnowsNothing {
    fn leaf(&self, _id: LeafId) -> Option<LeafFacts> {
        None
    }

    fn asset(&self, _id: AssetId) -> Option<AssetFacts> {
        None
    }
}

impl<'a> SeedWriter<'a> {
    /// A writer that writes into `target` and remembers names in `names`.
    pub(crate) fn new(target: Target<'a>, names: &'a Names) -> Self {
        Self {
            target: Some(target),
            names,
            source: StampSource::Cli,
            revisions: HashMap::new(),
            batching: false,
            pending: None,
        }
    }

    /// A writer that writes nothing and only remembers the names a seed uses: how an app built
    /// from a seed's template learns them.
    pub(crate) fn names_only(names: &'a Names) -> Self {
        Self {
            target: None,
            names,
            source: StampSource::Cli,
            revisions: HashMap::new(),
            batching: false,
            pending: None,
        }
    }

    /// Whether the writer writes, or only learns the names a seed uses.
    pub(crate) fn writes(&self) -> bool {
        self.target.is_some()
    }

    /// Moves the app clock, and in a kit app its framework clock with it; every later write is
    /// stamped with this time.
    ///
    /// # Panics
    ///
    /// Panics when `time` is not an RFC 3339 time.
    pub fn at(&mut self, time: &str) -> &mut Self {
        let at = parse_time(time);
        if let Some(target) = &self.target {
            target.clock.set(at);
            if let Some(app) = target.app {
                app.travel_to(at);
            }
        }
        self
    }

    /// The source recorded on later writes and revisions: Admin, Cli or Mcp. A new writer
    /// starts with Cli.
    pub fn source(&mut self, source: Source) -> &mut Self {
        self.source = source.into();
        self
    }

    /// Opens a batch: the calls after it write into one transaction, which
    /// [`commit_batch`](Self::commit_batch) commits, instead of committing one transaction each. A
    /// large seed loads much faster this way and stores the same rows. `user` is not allowed
    /// inside a batch: it provisions through a transaction of its own.
    pub(crate) fn begin_batch(&mut self) {
        assert!(!self.batching, "seed: a batch is already open");
        self.batching = true;
    }

    /// Commits the transaction of the open batch and closes the batch.
    ///
    /// # Panics
    ///
    /// When no batch is open, and when the commit fails.
    pub(crate) async fn commit_batch(&mut self) {
        assert!(self.batching, "seed: no batch is open");
        self.batching = false;
        if let Some(tx) = self.pending.take() {
            commit(tx, "a batch").await;
        }
    }

    /// A new leaf with its localization and working draft on one site, and revision 1
    /// ("created"), as `CreateLeaf` stores them. `parent` `None` puts the leaf at the root that
    /// fits its content type: the root leaf `/` for a routable type, `/_data` for another. The
    /// leaf becomes the last child of its parent. The root leaf's slug is the empty string on
    /// every site, whatever `slug` says.
    ///
    /// # Panics
    ///
    /// Panics when the site, the content type or the parent is unknown, when the fields do not
    /// pass the save tier of the app's schema, and when storage refuses the write.
    #[allow(
        clippy::too_many_arguments,
        reason = "a seed names every part of a leaf in one call"
    )]
    pub async fn leaf(
        &mut self,
        name: &str,
        content_type: &str,
        parent: Option<&str>,
        site: &str,
        slug: &str,
        fields: Value,
        by: By,
    ) {
        let leaf = self.leaf_id(name);
        let parent = parent.map(|parent| self.leaf_id(parent));
        let fields = self.substitute(fields);
        self.remember_actor(by);
        let number = self.count(leaf, site);
        let Some(target) = &self.target else {
            self.remember_revision(name, site, number);
            return;
        };
        let def = target
            .schema
            .content_type(content_type)
            .unwrap_or_else(|| panic!("seed: unknown content type {content_type:?} of {name}"));
        let parent = match parent {
            Some(parent) => ParentRef::Leaf(parent),
            None if def.routable => ParentRef::SiteRoot,
            None => ParentRef::DataRoot,
        };
        let site_group = target
            .sites
            .group_of(site)
            .unwrap_or_else(|| panic!("seed: unknown site {site:?} of {name}"))
            .handle()
            .to_owned();
        let document = Document {
            slug: slug_at(parent, slug),
            fields: applied(&target.schema, content_type, None, fields, name),
        };

        let mut tx = open(&mut self.pending, target, name).await;
        let stamp = self.stamp(&mut tx, by).await;
        tx.create_leaf(NewLeaf {
            id: leaf,
            site_group,
            content_type: content_type.to_owned(),
            parent,
            index: None,
            stamp: stamp.clone(),
        })
        .await
        .unwrap_or_else(|error| panic!("seed: creating {name} on {site}: {error}"));
        tx.create_localization(
            leaf,
            site,
            NewLocalization {
                document,
                stamp: stamp.clone(),
            },
        )
        .await
        .unwrap_or_else(|error| panic!("seed: localizing {name} on {site}: {error}"));
        self.append(
            &mut tx,
            leaf,
            name,
            site,
            number,
            RevisionEvent::Created,
            json!({}),
            &stamp,
        )
        .await;
        close(&mut self.pending, self.batching, tx, name).await;
    }

    /// The leaf on another site of its group: localization, working draft, revision 1
    /// ("created"). The root leaf's slug is the empty string, whatever `slug` says.
    ///
    /// # Panics
    ///
    /// As [`leaf`](Self::leaf).
    pub async fn localize(&mut self, leaf: &str, site: &str, slug: &str, fields: Value, by: By) {
        let name = leaf;
        let leaf = self.leaf_id(name);
        let fields = self.substitute(fields);
        self.remember_actor(by);
        let number = self.count(leaf, site);
        let Some(target) = &self.target else {
            self.remember_revision(name, site, number);
            return;
        };

        let mut tx = open(&mut self.pending, target, name).await;
        let stamp = self.stamp(&mut tx, by).await;
        let (content_type, parent) = placed(&mut tx, leaf, name).await;
        let document = Document {
            slug: slug_at(parent, slug),
            fields: applied(&target.schema, &content_type, None, fields, name),
        };
        tx.create_localization(
            leaf,
            site,
            NewLocalization {
                document,
                stamp: stamp.clone(),
            },
        )
        .await
        .unwrap_or_else(|error| panic!("seed: localizing {name} on {site}: {error}"));
        self.append(
            &mut tx,
            leaf,
            name,
            site,
            number,
            RevisionEvent::Created,
            json!({}),
            &stamp,
        )
        .await;
        close(&mut self.pending, self.batching, tx, name).await;
    }

    /// A partial update of the working draft (a patch of top-level fields, as `UpdateLeaf`
    /// takes it) and a revision "updated". The slug stays. Shared fields are not synced to the
    /// group's other sites: a seed that changes one writes each site itself.
    ///
    /// # Panics
    ///
    /// As [`leaf`](Self::leaf), and when the leaf has no working draft on the site.
    pub async fn save(&mut self, leaf: &str, site: &str, fields: Value, by: By) {
        let name = leaf;
        let leaf = self.leaf_id(name);
        let fields = self.substitute(fields);
        self.remember_actor(by);
        let counted = self.count(leaf, site);
        let Some(target) = &self.target else {
            self.remember_revision(name, site, counted);
            return;
        };

        let mut tx = open(&mut self.pending, target, name).await;
        let stamp = self.stamp(&mut tx, by).await;
        let number = next_revision(&mut tx, leaf, site, name).await;
        let stored = tx
            .load(leaf, site, Variant::Draft)
            .await
            .unwrap_or_else(|error| panic!("seed: reading {name} on {site}: {error}"))
            .unwrap_or_else(|| panic!("seed: {name} has no working draft on {site}"));
        let content_type = stored.summary.content_type.clone();
        let document = Document {
            slug: stored.document.slug,
            fields: applied(
                &target.schema,
                &content_type,
                Some(&stored.document.fields),
                fields,
                name,
            ),
        };
        tx.write_draft(
            leaf,
            site,
            DraftWrite {
                expected: None,
                document,
                stamp: stamp.clone(),
            },
        )
        .await
        .unwrap_or_else(|error| panic!("seed: saving {name} on {site}: {error}"));
        self.append(
            &mut tx,
            leaf,
            name,
            site,
            number,
            RevisionEvent::Updated,
            json!({}),
            &stamp,
        )
        .await;
        close(&mut self.pending, self.batching, tx, name).await;
    }

    /// The working draft becomes the live version, with `published_at` the current time; a revision
    /// "published" whose number the working draft and the live version both point to. A pending
    /// scheduled snapshot is removed.
    ///
    /// # Panics
    ///
    /// When the leaf has no localization on the site, and when storage refuses the write.
    pub async fn publish(&mut self, leaf: &str, site: &str, by: By) {
        let name = leaf;
        let leaf = self.leaf_id(name);
        self.remember_actor(by);
        let counted = self.count(leaf, site);
        let Some(target) = &self.target else {
            self.remember_revision(name, site, counted);
            return;
        };

        let mut tx = open(&mut self.pending, target, name).await;
        let stamp = self.stamp(&mut tx, by).await;
        let number = next_revision(&mut tx, leaf, site, name).await;
        let had_snapshot = tx
            .head(leaf, site)
            .await
            .unwrap_or_else(|error| panic!("seed: reading {name} on {site}: {error}"))
            .is_some_and(|head| head.has_scheduled);
        tx.publish(leaf, site, PublishFrom::Draft, stamp.clone())
            .await
            .unwrap_or_else(|error| panic!("seed: publishing {name} on {site}: {error}"));
        // The leaf is live now, so its scheduled snapshot goes.
        if had_snapshot {
            tx.clear_scheduled(leaf, site)
                .await
                .unwrap_or_else(|error| panic!("seed: unscheduling {name} on {site}: {error}"));
        }
        self.append(
            &mut tx,
            leaf,
            name,
            site,
            number,
            RevisionEvent::Published,
            json!({}),
            &stamp,
        )
        .await;
        tx.set_revision_pointer(leaf, site, DocKind::Live, Some(number))
            .await
            .unwrap_or_else(|error| panic!("seed: pointing the live version of {name}: {error}"));
        close(&mut self.pending, self.batching, tx, name).await;
    }

    /// A schedule row of a localization through the schedule store, set now by `by`, as
    /// `ScheduleLeaf` stores it. With `revision`, also the scheduled snapshot and its revision
    /// "scheduled": the snapshot is a copy of the working draft, the revision carries
    /// `{ "publish_at", "unpublish_at" }`, and the working draft and the snapshot both point to it.
    /// Times are RFC 3339; at least one of them is given.
    ///
    /// # Panics
    ///
    /// When a time is not RFC 3339, when neither time is given, when the leaf has no localization
    /// on the site, and when storage refuses the write.
    pub async fn schedule(
        &mut self,
        leaf: &str,
        site: &str,
        publish_at: Option<&str>,
        unpublish_at: Option<&str>,
        by: By,
        revision: bool,
    ) {
        let name = leaf;
        let leaf = self.leaf_id(name);
        self.remember_actor(by);
        let details = json!({
            "publish_at": publish_at.map(wire_time),
            "unpublish_at": unpublish_at.map(wire_time),
        });
        let counted = revision.then(|| self.count(leaf, site));
        let Some(target) = &self.target else {
            if let Some(counted) = counted {
                self.remember_revision(name, site, counted);
            }
            return;
        };

        let mut tx = open(&mut self.pending, target, name).await;
        let stamp = self.stamp(&mut tx, by).await;
        if revision {
            let number = next_revision(&mut tx, leaf, site, name).await;
            tx.snapshot_scheduled(leaf, site, stamp.clone())
                .await
                .unwrap_or_else(|error| panic!("seed: scheduling {name} on {site}: {error}"));
            self.append(
                &mut tx,
                leaf,
                name,
                site,
                number,
                RevisionEvent::Scheduled,
                details,
                &stamp,
            )
            .await;
            tx.set_revision_pointer(leaf, site, DocKind::Scheduled, Some(number))
                .await
                .unwrap_or_else(|error| {
                    panic!("seed: pointing the scheduled snapshot of {name}: {error}")
                });
        }
        let actor = crate::storage::actor_ref(stamp.actor, &stamp.names);
        schedule_store::replace(
            &mut tx,
            leaf,
            site,
            &NewSchedule {
                publish_at: publish_at.map(parse_time),
                unpublish_at: unpublish_at.map(parse_time),
                scheduled_at: stamp.at,
                by: &actor,
            },
        )
        .await
        .unwrap_or_else(|error| panic!("seed: the schedule of {name} on {site}: {error}"));
        close(&mut self.pending, self.batching, tx, name).await;
    }

    /// Moves a leaf and its subtree to the trash at the app clock's time, as `by`: the trash marks
    /// through storage and the trash item through the trash store, without the delete's checks,
    /// audit entry or event.
    ///
    /// # Panics
    ///
    /// When storage or the trash store refuses the write.
    pub async fn trash_leaf(&mut self, leaf: &str, by: By) {
        let name = leaf;
        let leaf = self.leaf_id(name);
        self.remember_actor(by);
        let Some(target) = &self.target else {
            return;
        };

        let mut tx = open(&mut self.pending, target, name).await;
        let stamp = self.stamp(&mut tx, by).await;
        let at = stamp.at;
        let actor = crate::storage::actor_ref(stamp.actor, &stamp.names);
        let entered = tx
            .trash(leaf, stamp)
            .await
            .unwrap_or_else(|error| panic!("seed: trashing {name}: {error}"));
        crate::editorial::trash::record_leaf(&mut tx, leaf, &entered, &actor, at)
            .await
            .unwrap_or_else(|error| panic!("seed: the trash item of {name}: {error}"));
        close(&mut self.pending, self.batching, tx, name).await;
    }

    /// Moves an asset this writer seeded to the trash at the app clock's time, as `by`: the row as
    /// `DeleteAsset` leaves it, its trash item, and its objects under the trash prefix, whose token
    /// is derived from the asset's symbolic name so that every load stores the same keys. No audit
    /// entry and no event.
    ///
    /// # Panics
    ///
    /// When the asset is unknown or the write is refused.
    pub async fn trash_asset(&mut self, asset: &str, by: By) {
        let name = asset;
        let id = AssetId::from_uuid(self.remember(name)).expect("a fixture id is never nil");
        self.remember_actor(by);
        let Some(target) = &self.target else {
            return;
        };
        let token = fixture_id(&format!("trash.{name}")).simple().to_string();
        let app = target.app;
        let mut tx = open(&mut self.pending, target, name).await;
        let stamp = self.stamp(&mut tx, by).await;
        let at = stamp.at;
        let by_ref = crate::storage::actor_ref(stamp.actor, &stamp.names);
        let actor = seed_actor(by);
        let trashed = match app {
            Some(app) => {
                app.scope(async || {
                    crate::asset::trash_below(&mut tx, id, &token, actor, &by_ref, at).await
                })
                .await
            }
            None => crate::asset::trash_below(&mut tx, id, &token, actor, &by_ref, at).await,
        };
        trashed.unwrap_or_else(|error| panic!("seed: trashing the asset {name}: {error}"));
        close(&mut self.pending, self.batching, tx, name).await;
    }

    /// A user with role assignments, through `oxleaf::auth::provision::user`, created now on the
    /// app clock: `name` is its symbolic name (`user.ada`), `status` `invited`, `active` or
    /// `deactivated`. An invited user has no password; every other one has `FIXTURE_PASSWORD`.
    /// `last_sign_in_at` is an RFC 3339 time or `None`. Tests act as the user with
    /// `app.as_user(…)`.
    ///
    /// # Panics
    ///
    /// Panics for an unknown status or time, and when provisioning refuses the user.
    pub async fn user(
        &mut self,
        name: &str,
        user: SeedUser,
        status: &str,
        last_sign_in_at: Option<&str>,
    ) {
        assert!(
            !self.batching,
            "seed: a user is provisioned outside a batch"
        );
        let uuid = self.remember(name);
        self.names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .know_user(uuid, &user);
        let Some(target) = &self.target else {
            return;
        };
        let status: UserStatus = status
            .parse()
            .unwrap_or_else(|_| panic!("seed: unknown status {status:?} of {name}"));
        let password = (status != UserStatus::Invited).then_some(super::ux::FIXTURE_PASSWORD);
        users::provision_user(
            &target.storage,
            &target.sites,
            UserId::from_uuid(uuid).expect("never nil"),
            &user,
            status,
            password,
            last_sign_in_at.map(parse_time),
        )
        .await;
    }

    /// The pending invitation of an invited user, with a fixed token, created now on the app
    /// clock, through `oxleaf::auth::provision::invitation`.
    ///
    /// # Panics
    ///
    /// Panics for a time that is not RFC 3339, and when provisioning refuses the invitation.
    pub async fn invitation(&mut self, user: &str, token: &str, expires_at: &str) {
        let id = UserId::from_uuid(self.remember(user)).expect("never nil");
        let Some(target) = &self.target else {
            return;
        };
        let expires_at = parse_time(expires_at);
        let mut tx = open(&mut self.pending, target, user).await;
        crate::auth::provision::invitation(&mut tx, id, Some(token), expires_at)
            .await
            .unwrap_or_else(|error| panic!("seed: the invitation of {user}: {error}"));
        close(&mut self.pending, self.batching, tx, user).await;
    }

    /// The stored last used site of a user.
    ///
    /// # Panics
    ///
    /// Panics when the user has no row.
    pub async fn ui_state(&mut self, user: &str, last_site: &str) {
        let id = UserId::from_uuid(self.remember(user)).expect("never nil");
        let Some(target) = &self.target else {
            return;
        };
        let mut tx = open(&mut self.pending, target, user).await;
        crate::auth::store::put_last_site(&mut tx, id, last_site)
            .await
            .unwrap_or_else(|error| panic!("seed: the UI state of {user}: {error}"));
        close(&mut self.pending, self.batching, tx, user).await;
    }

    /// An agent token of `owner` (a symbolic user name) through `oxleaf::auth::provision::token`,
    /// created now on the app clock: `name` is its symbolic name (`token.contentAgent`), `label`
    /// the token's name, `secret` its fixed secret (`oxl_` and 43 characters), `scopes` the JSON
    /// form `{ "<site>": ["view", "edit"] }`, `expires_at` an RFC 3339 time and `last_used_at`
    /// one or `None`. Tests act as the token with `app.as_token(…)`.
    ///
    /// # Panics
    ///
    /// Panics for scopes or times of the wrong form, and when provisioning refuses the token.
    #[allow(
        clippy::too_many_arguments,
        reason = "a seed names every part of a token in one call"
    )]
    pub async fn token(
        &mut self,
        name: &str,
        owner: &str,
        label: &str,
        secret: &str,
        scopes: Value,
        expires_at: &str,
        last_used_at: Option<&str>,
    ) {
        let id = self.remember(name);
        let owner_id = self.remember(owner);
        self.names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tokens
            .insert(
                name.to_owned(),
                KnownToken {
                    id,
                    owner: owner_id,
                },
            );
        let Some(target) = &self.target else {
            return;
        };
        let scopes: TokenScopes = serde_json::from_value(scopes)
            .unwrap_or_else(|error| panic!("seed: the scopes of {name}: {error}"));
        let mut tx = open(&mut self.pending, target, name).await;
        provision::token(
            &mut tx,
            ProvisionToken {
                id: Some(TokenId::from_uuid(id).expect("never nil")),
                owner: UserId::from_uuid(owner_id).expect("never nil"),
                name: label.to_owned(),
                secret: Some(secret.to_owned()),
                scopes,
                expires_at: parse_time(expires_at),
                last_used_at: last_used_at.map(parse_time),
            },
        )
        .await
        .unwrap_or_else(|error| panic!("seed: the token {name}: {error}"));
        close(&mut self.pending, self.batching, tx, name).await;
    }

    /// A folder, with the spelling given; the missing folders above it are created too. Written
    /// at the app clock's time through the asset library's path recreation.
    ///
    /// # Panics
    ///
    /// Panics when the path breaks the folder rules or cannot be stored.
    pub async fn folder(&mut self, path: &str) {
        let Some(target) = &self.target else {
            return;
        };
        crate::asset::validate_path(path)
            .unwrap_or_else(|problem| panic!("seed: the folder {path}: {}", problem.key));
        let at = crate::clock::Clock::now(target.clock);
        let mut tx = open(&mut self.pending, target, path).await;
        crate::asset::recreate_path(&mut tx, path, at)
            .await
            .unwrap_or_else(|error| panic!("seed: the folder {path}: {error}"));
        close(&mut self.pending, self.batching, tx, path).await;
    }

    /// An asset under a symbolic name, through `oxleaf::asset::import` with `derivatives: All`:
    /// `path` is its folder and filename (`images/team/ada.jpg`), `focal` its focal point (ignored
    /// for a file that is no image), `alt` its alt text per site, uploaded by `by` at the app
    /// clock's time, with an empty credit and no title.
    ///
    /// # Panics
    ///
    /// Panics when the file or its metadata is refused, and when it cannot be stored.
    pub async fn asset(
        &mut self,
        name: &str,
        path: &str,
        bytes: &[u8],
        focal: (u8, u8),
        alt: &[(&str, &str)],
        by: By,
    ) {
        let id = AssetId::from_uuid(self.remember(name)).expect("a fixture id is never nil");
        self.remember_actor(by);
        let Some(target) = &self.target else {
            return;
        };
        let (folder, filename) = path.rsplit_once('/').unwrap_or(("", path));
        let uploaded_by = seed_actor(by);
        let file_type_is_image = matches!(
            filename
                .rsplit_once('.')
                .map(|(_, ext)| ext.to_ascii_lowercase())
                .as_deref(),
            Some("jpg" | "jpeg" | "png" | "webp" | "gif" | "svg" | "avif")
        );
        let asset = crate::asset::ImportAsset {
            id,
            filename: filename.to_owned(),
            folder: folder.to_owned(),
            bytes: laravel::storage::Bytes::copy_from_slice(bytes),
            meta: alt
                .iter()
                .map(|(site, alt)| {
                    (
                        (*site).to_owned(),
                        crate::asset::AssetMeta {
                            alt: (*alt).to_owned(),
                            title: String::new(),
                        },
                    )
                })
                .collect(),
            credit: String::new(),
            focal_point: file_type_is_image.then_some(crate::asset::FocalPoint {
                x: focal.0,
                y: focal.1,
            }),
            uploaded_by,
            created_at: crate::clock::Clock::now(target.clock),
            derivatives: crate::asset::ImportDerivatives::All,
            trashed: None,
        };
        let app = target.app;
        let mut tx = open(&mut self.pending, target, name).await;
        let imported = match app {
            Some(app) => {
                app.scope(async || crate::asset::import(&mut tx, asset).await)
                    .await
            }
            None => crate::asset::import(&mut tx, asset).await,
        };
        imported.unwrap_or_else(|error| panic!("seed: the asset {name}: {error}"));
        close(&mut self.pending, self.batching, tx, name).await;
    }

    /// A redirect under a symbolic name, through the redirect store, created and last changed at
    /// the app clock's time: `to` is `{ "leaf": "@id:<name>" }` (or a leaf's UUID) or
    /// `{ "url": "<path or URL>" }`, `redirect_type` 301 or 302, `origin` `automatic` or
    /// `manual`. It writes no audit entry and emits no event.
    ///
    /// # Panics
    ///
    /// Panics for a target, type or origin of another form, and when the redirect cannot be stored.
    pub async fn redirect(
        &mut self,
        name: &str,
        site: &str,
        from: &str,
        to: Value,
        redirect_type: u16,
        origin: &str,
    ) {
        let id = RedirectId::from_uuid(self.remember(name)).expect("a fixture id is never nil");
        let to: RedirectTarget = serde_json::from_value(self.substitute(to))
            .unwrap_or_else(|error| panic!("seed: the target of {name}: {error}"));
        let status = RedirectStatus::from_code(i64::from(redirect_type))
            .unwrap_or_else(|| panic!("seed: the type of {name} is {redirect_type}"));
        let origin = RedirectOrigin::from_stored(origin)
            .unwrap_or_else(|| panic!("seed: the origin of {name} is {origin:?}"));
        let Some(target) = &self.target else {
            return;
        };
        let at = crate::clock::truncate_to_millis(crate::clock::Clock::now(target.clock));
        let redirect = Redirect {
            id,
            site: site.to_owned(),
            from: from.to_owned(),
            to,
            status,
            origin,
            created_at: at,
            updated_at: at,
        };
        let mut tx = open(&mut self.pending, target, name).await;
        tx.scope(async |tx| redirect_store::insert(&tx.framework(), &redirect).await)
            .await
            .unwrap_or_else(|error| panic!("seed: the redirect {name}: {error}"));
        close(&mut self.pending, self.batching, tx, name).await;
    }

    /// One audit entry with explicit members, through `AuditLog::append` at the app clock's time.
    /// Seeding writes no other entry.
    ///
    /// ```ignore
    /// seed.audit(json!({
    ///     "code": "updated", "action": "UpdateLeaf",
    ///     "actor": "user.eddie", "source": "admin",
    ///     "target": { "kind": "leaf", "id": "leaf.services", "label": "Services" },
    ///     "site": "demo-en",
    ///     "details": { "changed_fields": ["blocks"], "revision": 3 }
    /// })).await;
    /// ```
    ///
    /// The members: `code` (an audit code) and `action` (the struct name); `actor`, a symbolic
    /// name (`"user.ada"`, `"token.contentAgent"`) or `"system"`, stored with the names it has
    /// now (a token's from the token store, else from the UX fixture's people); `source`
    /// (`admin`, `cli`, `mcp`, `scheduler`); `target`, `null` or `{ kind, id, label }` with `id`
    /// a symbolic name or `null`; `site`; `site_group`, which a leaf target without it takes from
    /// `site` or else from the stored leaf; `details`, an object (`{}` when absent) in which a
    /// string `"@id:<name>"` becomes the UUID of that name; and `at`, an RFC 3339 time that
    /// moves the app clock first. Unknown members are refused.
    ///
    /// # Panics
    ///
    /// Panics for a member that is missing, unknown or of the wrong form, and when the entry
    /// cannot be stored.
    pub async fn audit(&mut self, entry: Value) {
        let Value::Object(mut members) = entry else {
            panic!("seed: an audit entry is not a JSON object")
        };
        let text = |members: &mut Map<String, Value>, key: &str| -> Option<String> {
            match members.remove(key) {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => Some(text),
                Some(other) => panic!("seed: the audit member {key} is not a string: {other}"),
            }
        };
        if let Some(at) = text(&mut members, "at") {
            self.at(&at);
        }
        let code_text = text(&mut members, "code").expect("seed: an audit entry needs `code`");
        let code: AuditCode = code_text
            .parse()
            .unwrap_or_else(|error| panic!("seed: {error}"));
        let action = text(&mut members, "action").expect("seed: an audit entry needs `action`");
        let actor = text(&mut members, "actor").expect("seed: an audit entry needs `actor`");
        let source = text(&mut members, "source").expect("seed: an audit entry needs `source`");
        let source = Source::from_wire(&source)
            .unwrap_or_else(|| panic!("seed: unknown audit source {source:?}"));
        let site = text(&mut members, "site");
        let mut site_group = text(&mut members, "site_group");
        let target = match members.remove("target") {
            None | Some(Value::Null) => None,
            Some(Value::Object(mut target)) => {
                let kind = text(&mut target, "kind").expect("seed: an audit target needs `kind`");
                let kind = TargetKind::from_wire(&kind)
                    .unwrap_or_else(|| panic!("seed: unknown audit target kind {kind:?}"));
                let id = text(&mut target, "id").map(|name| self.remember(&name));
                let label =
                    text(&mut target, "label").expect("seed: an audit target needs `label`");
                assert!(
                    target.is_empty(),
                    "seed: unknown audit target members {:?}",
                    target.keys().collect::<Vec<_>>()
                );
                Some(AuditTargetDraft { kind, id, label })
            }
            Some(other) => panic!("seed: the audit target is not an object: {other}"),
        };
        let details = match members.remove("details") {
            None | Some(Value::Null) => json!({}),
            Some(details @ Value::Object(_)) => self.substitute(details),
            Some(other) => panic!("seed: the audit details are not an object: {other}"),
        };
        assert!(
            members.is_empty(),
            "seed: unknown audit members {:?}",
            members.keys().collect::<Vec<_>>()
        );
        if actor != "system" {
            self.remember_who(Who::of(&actor));
        }
        let Some(target_app) = &self.target else {
            return;
        };

        let mut tx = open(&mut self.pending, target_app, &action).await;
        let actor = self.actor_ref(&mut tx, &actor).await;
        if site_group.is_none()
            && let Some(AuditTargetDraft {
                kind: TargetKind::Leaf,
                id: Some(leaf),
                ..
            }) = &target
        {
            site_group = match &site {
                Some(site) => target_app
                    .sites
                    .group_of(site)
                    .map(|group| group.handle().to_owned()),
                None => {
                    let leaf = LeafId::from_uuid(*leaf).expect("never nil");
                    tx.localizations(leaf)
                        .await
                        .unwrap_or_else(|error| panic!("seed: reading {leaf}: {error}"))
                        .first()
                        .map(|summary| summary.site_group.clone())
                }
            };
        }
        let entry = NewAuditEntry {
            at: crate::clock::Clock::now(target_app.clock),
            actor,
            source,
            code,
            action: action.clone(),
            target,
            site,
            site_group,
            details,
        };
        target_app
            .audit
            .append(&mut tx, entry)
            .await
            .unwrap_or_else(|error| panic!("seed: the audit entry {action}: {error}"));
        close(&mut self.pending, self.batching, tx, &action).await;
    }

    /// The actor of an audit entry with the names it has now: a user's from `oxleaf_users` (else
    /// the UX fixture's people), a token's from the token store (else the UX fixture's people),
    /// or the system actor.
    async fn actor_ref(&self, tx: &mut Tx, actor: &str) -> ActorRef {
        if actor == "system" {
            return ActorRef {
                namespace: None,
                kind: ActorKind::System,
                user: None,
                name: None,
                token: None,
                token_name: None,
            };
        }
        let stamp = self.stamp_of(tx, Who::of(actor)).await;
        match stamp.actor {
            StampActor::User(user) => ActorRef {
                namespace: None,
                kind: ActorKind::User,
                user: Some(user),
                name: stamp.names.name,
                token: None,
                token_name: None,
            },
            StampActor::Token(token) => ActorRef {
                namespace: None,
                kind: ActorKind::Token,
                user: stamp.names.user,
                name: stamp.names.name,
                token: Some(token),
                token_name: stamp.names.token_name,
            },
            StampActor::System => unreachable!("a symbolic name is a user or a token"),
        }
    }

    /// The UUID of a symbolic name, remembered.
    fn remember(&self, name: &str) -> Uuid {
        let id = fixture_id(name);
        self.names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .names
            .insert(name.to_owned(), id);
        id
    }

    /// Remembers the names a stamp by `by` uses: the user, or the token and its owner.
    fn remember_actor(&self, by: By) {
        self.remember_who(by.into());
    }

    /// Remembers the names a write by `who` uses: the user, or the token and its owner (a token
    /// this writer seeded with [`token`](Self::token) has its owner remembered already).
    fn remember_who(&self, who: Who<'_>) {
        match who {
            Who::User(user) => {
                self.remember(user);
            }
            Who::Token(token) => {
                self.remember(token);
                if let Some((_, owner)) = super::ux::people::token(token) {
                    self.remember(owner);
                }
            }
            Who::System => {}
        }
    }

    fn leaf_id(&self, name: &str) -> LeafId {
        LeafId::from_uuid(self.remember(name)).expect("a fixture id is never nil")
    }

    /// `fields` with every string `"@id:<name>"` replaced by the UUID of that name.
    fn substitute(&self, fields: Value) -> Value {
        match fields {
            Value::String(text) => match text.strip_prefix("@id:") {
                Some(name) => Value::String(self.remember(name).to_string()),
                None => Value::String(text),
            },
            Value::Array(items) => Value::Array(
                items
                    .into_iter()
                    .map(|item| self.substitute(item))
                    .collect(),
            ),
            Value::Object(members) => Value::Object(
                members
                    .into_iter()
                    .map(|(key, value)| (key, self.substitute(value)))
                    .collect::<Map<String, Value>>(),
            ),
            other => other,
        }
    }

    /// The stamp of a write by `by` now, read through `tx`: the actor with its names, the writer's
    /// source and the app clock's time.
    async fn stamp(&self, tx: &mut Tx, by: By) -> Stamp {
        self.stamp_of(tx, by.into()).await
    }

    /// The stamp of a write by `who` now, as [`stamp`](Self::stamp).
    async fn stamp_of(&self, tx: &mut Tx, who: Who<'_>) -> Stamp {
        let (actor, names) = match who {
            Who::User(user) => {
                let id = UserId::from_uuid(self.remember(user)).expect("never nil");
                let names = StampNames {
                    user: Some(id),
                    name: user_name(tx, user, id).await,
                    token_name: None,
                };
                (StampActor::User(id), names)
            }
            Who::Token(token) => {
                let id = TokenId::from_uuid(self.remember(token)).expect("never nil");
                let stored = crate::auth::token::get(tx, id)
                    .await
                    .unwrap_or_else(|error| panic!("seed: reading the token {token}: {error}"));
                let names = match stored {
                    // The names of the token store: the token's own and its owner's.
                    Some(record) => StampNames {
                        user: Some(record.owner),
                        name: crate::auth::store::user_name(tx, record.owner)
                            .await
                            .unwrap_or_else(|error| {
                                panic!("seed: reading the owner of {token}: {error}")
                            }),
                        token_name: Some(record.name),
                    },
                    None => {
                        let (label, owner) = super::ux::people::token(token)
                            .unwrap_or_else(|| panic!("seed: unknown token {token:?}"));
                        let owner_id = UserId::from_uuid(self.remember(owner)).expect("never nil");
                        StampNames {
                            user: Some(owner_id),
                            name: user_name(tx, owner, owner_id).await,
                            token_name: Some(label.to_owned()),
                        }
                    }
                };
                (StampActor::Token(id), names)
            }
            Who::System => (StampActor::System, StampNames::default()),
        };
        let at = match &self.target {
            Some(target) => crate::clock::Clock::now(target.clock),
            None => Timestamp::UNIX_EPOCH,
        };
        Stamp {
            actor,
            source: self.source,
            at,
            names,
        }
    }

    /// The UUID of revision `number` of a leaf on a site, remembered under its symbolic name
    /// `revision.<leaf name without "leaf.">.<site>.<number>`.
    fn remember_revision(&self, leaf: &str, site: &str, number: u32) -> Uuid {
        let short = leaf.strip_prefix("leaf.").unwrap_or(leaf);
        self.remember(&format!("revision.{short}.{site}.{number}"))
    }

    /// The number of the next revision of a localization by the writer's own count: the number
    /// itself for a writer without a target, which cannot ask the storage, and for a
    /// localization that is being created (it has no revision yet).
    fn count(&mut self, leaf: LeafId, site: &str) -> u32 {
        let counted = self
            .revisions
            .entry((leaf.as_uuid(), site.to_owned()))
            .or_insert(0);
        *counted += 1;
        *counted
    }

    /// Records revision `number` of a localization from its working draft through the editorial
    /// module's revision function: the event, the details (`{}` when there are none), the stamp,
    /// no autosave run; the working draft then points to it. Its id is the UUID of
    /// `revision.<leaf name>.<site>.<number>`.
    #[allow(
        clippy::too_many_arguments,
        reason = "every member of the revision is given"
    )]
    async fn append(
        &self,
        tx: &mut Tx,
        leaf: LeafId,
        name: &str,
        site: &str,
        number: u32,
        event: RevisionEvent,
        details: Value,
        stamp: &Stamp,
    ) {
        let id = self.remember_revision(name, site, number);
        let recorded = revision::record(
            tx,
            leaf,
            site,
            Record {
                id: RevisionId::from_uuid(id).expect("never nil"),
                event,
                detail: details,
                stamp,
                autosave_run: None,
                before: Pointers::default(),
            },
        )
        .await
        .unwrap_or_else(|error| panic!("seed: revision {number} of {name} on {site}: {error}"));
        assert_eq!(
            recorded.number, number,
            "seed: the revision of {name} on {site} got another number"
        );
    }
}

/// The number the next revision of an existing localization gets: `last_revision + 1`, read
/// through `tx`. A writer that created the localization itself has counted the same number;
/// one that writes into content it did not create (a test's seed on the UX fixture) has not.
async fn next_revision(tx: &mut Tx, leaf: LeafId, site: &str, name: &str) -> u32 {
    let last = tx
        .head(leaf, site)
        .await
        .unwrap_or_else(|error| panic!("seed: reading {name} on {site}: {error}"))
        .map_or(0, |head| head.last_revision);
    last + 1
}

/// The name a stamp stores for a user: the one `oxleaf_users` holds, else the one of the UX
/// fixture's people.
async fn user_name(tx: &mut Tx, symbolic: &str, id: UserId) -> Option<String> {
    let stored = crate::auth::store::user_name(tx, id)
        .await
        .unwrap_or_else(|error| panic!("seed: reading the name of {symbolic}: {error}"));
    stored.or_else(|| super::ux::people::user_name(symbolic).map(str::to_owned))
}

/// The actor of a write by `by`.
///
/// # Panics
///
/// Panics for a token the UX fixture does not know.
fn seed_actor(by: By) -> crate::action::Actor {
    match by {
        By::User(user) => crate::action::Actor::User {
            user: UserId::from_uuid(fixture_id(user)).expect("never nil"),
        },
        By::Token(token) => {
            let (_, owner) = super::ux::people::token(token)
                .unwrap_or_else(|| panic!("seed: unknown token {token:?}"));
            crate::action::Actor::Token {
                token: TokenId::from_uuid(fixture_id(token)).expect("never nil"),
                owner: UserId::from_uuid(fixture_id(owner)).expect("never nil"),
            }
        }
        By::System => crate::action::Actor::System,
    }
}

/// A time of a seed: RFC 3339, truncated to whole milliseconds.
fn parse_time(time: &str) -> Timestamp {
    crate::clock::truncate_to_millis(
        crate::time::parse(time).unwrap_or_else(|error| panic!("seed time {time:?}: {error}")),
    )
}

/// The time of a schedule in its wire form.
fn wire_time(time: &str) -> String {
    crate::time::wire(parse_time(time))
}

/// The stored document of a seed's fields: `apply` on the stored working draft, or on a new
/// document (every field at its default), at the save tier of the app's schema.
fn applied(
    schema: &SchemaDescription,
    content_type: &str,
    stored: Option<&Fields>,
    fields: Value,
    name: &str,
) -> Fields {
    let Value::Object(input) = fields else {
        panic!("seed: the fields of {name} are not a JSON object")
    };
    match schema.apply(content_type, stored, &input, &KnowsNothing) {
        Ok(applied) => applied.document,
        Err(ApplyError::Invalid(problems)) => panic!(
            "seed does not fit this app's schema: {name}: {}",
            problems
                .first()
                .map(|problem| format!("{} at {}", problem.key, problem.path))
                .unwrap_or_default()
        ),
        Err(ApplyError::Schema(error)) => {
            panic!("seed does not fit this app's schema: {name}: {error}")
        }
    }
}

async fn begin(target: &Target<'_>, name: &str) -> Tx {
    target
        .storage
        .begin()
        .await
        .unwrap_or_else(|error| panic!("seed: no transaction for {name}: {error}"))
}

async fn commit(tx: Tx, name: &str) {
    tx.commit()
        .await
        .unwrap_or_else(|error| panic!("seed: committing {name}: {error}"));
}

/// The transaction a call writes into: the open batch's (`pending`, once its first call began it),
/// else a new one.
async fn open(pending: &mut Option<Tx>, target: &Target<'_>, name: &str) -> Tx {
    match pending.take() {
        Some(tx) => tx,
        None => begin(target, name).await,
    }
}

/// Ends a call's writes: back to the open batch, or committed when no batch is open.
async fn close(pending: &mut Option<Tx>, batching: bool, tx: Tx, name: &str) {
    if batching {
        *pending = Some(tx);
    } else {
        commit(tx, name).await;
    }
}

/// The content type and the parent of a stored leaf, from any of its localizations.
async fn placed(tx: &mut Tx, leaf: LeafId, name: &str) -> (String, ParentRef) {
    let row = tx
        .localizations(leaf)
        .await
        .unwrap_or_else(|error| panic!("seed: reading {name}: {error}"))
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("seed: no leaf {name}"));
    (row.content_type, row.parent)
}

/// The slug a seed stores for a leaf under `parent`: the root leaf has the empty slug on every
/// site, so a seed that names one for it does not break the tree.
fn slug_at(parent: ParentRef, slug: &str) -> String {
    match parent {
        ParentRef::SiteRoot => String::new(),
        ParentRef::DataRoot | ParentRef::Leaf(_) => slug.to_owned(),
    }
}
