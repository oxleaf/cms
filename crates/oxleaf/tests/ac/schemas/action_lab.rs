//! The schema `ActionLab` of docs/spec/actions.md 14: a small app for the ACs that test the
//! dispatcher without depending on another spec's action semantics.
//!
//! - Site group `lab` with one site `lab-en` (locale `en`, no prefix) on the kit's default origin,
//!   which is also the admin origin.
//! - Content type `note` (`Note`, routable): `title` text, required, at most 120 characters;
//!   `body` text, at most 300 characters.
//! - Panel: the tree panel "Notes" (`notes`) from `/`.
//! - Role `lab-editor`: the leaf actions `view` and `edit`, the capability `audit.view`.
//! - Role `lab-admin`, registered after `lab-editor`, assigned to nobody, with the single
//!   capability `users.manage`. actions.md 14 lists `lab-editor` only, but an app in which no role
//!   holds `users.manage` does not boot (editorial-access.md 12.1, boot check 4); `HarnessMini`
//!   has the same addition (decision D-1 of S-07). A deviation of the slice S-08.
//! - User `lab-editor` ("Lab Editor", `lab-editor@oxleaf.test`, active), role `lab-editor` on the
//!   site group `lab`. Its fixture name is `lab` (`user.lab`); a test acts as it with
//!   `app.as_user("lab-editor")`.
//! - Content: the leaf `lab.note` at `/` on `lab-en`, title "Note", a working draft, not
//!   published, written by `lab-editor` at `FIXTURE_NOW`.
//! - The token `lab.token` (name "Lab token"), owner `lab-editor`, scopes
//!   `{ "lab-en": ["view", "edit"] }`, created at `FIXTURE_NOW`, expiring at
//!   2027-12-01T12:00:00Z, never used; its secret is [`LAB_TOKEN`]. actions.md 14 leaves the
//!   name, the secret and the expiry open (decision 4 of the S-09 plan). A test acts as it with
//!   `app.as_token("lab.token")`.
//! - The test action [`TouchNote`], registered with `Oxleaf::action::<TouchNote>()`.
//!
//! [`LabClash`], [`LabFlagClash`], [`QueueNote`] and [`ProbeNote`] are the further test actions of
//! actions.md 14; only the tests that need them register them. [`LateNote`] is a test action of
//! the kit's own tests, not of actions.md 14.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use oxleaf::action::{
    Action, ActionCx, ActionMeta, Actor, AuditDraft, AuditTargetDraft, ContentEvent, ErrorData,
    EventMeta, Handle, Outcome, Permission,
};
use oxleaf::audit::TargetKind;
use oxleaf::id::LeafId;
use oxleaf::prelude::*;
use oxleaf::storage::{
    DraftWrite, LeafSummary, Stamp, StampActor, StampNames, StorageRead, Variant, Version,
};
use oxleaf::testing::seed::By;
use oxleaf::testing::{SeedUser, TestApp, TestAppBuilder, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The site of `ActionLab`.
pub const SITE: &str = "lab-en";

/// The secret of the token `lab.token`: `oxl_` and 43 characters of base64url.
pub const LAB_TOKEN: &str = "oxl_labTokenLabTokenLabTokenLabTokenLabTokenLab";

/// `note` of `ActionLab`.
#[derive(ContentType)]
pub struct Note {
    #[field(required, max = 120)]
    pub title: String,
    #[field(max = 300)]
    pub body: String,
}

/// The registration of `ActionLab`, with the test action `TouchNote`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Note>();
    ox.site_group("lab", |group| {
        group.site(SITE, |site| site.locale("en"));
        group.panels("Content", [Panel::tree("Notes").from("/")]);
    });
    ox.role(
        Role::new("lab-editor")
            .allow([View, Edit])
            .capabilities([Capability::AuditView]),
    );
    ox.role(Role::new("lab-admin").capabilities([Capability::UsersManage]));
    ox.action::<TouchNote>();
}

/// The user `lab-editor` of `ActionLab`.
pub fn lab_editor() -> SeedUser {
    SeedUser {
        name: "Lab Editor",
        email: "lab-editor@oxleaf.test",
        admin_language: "en",
        assignments: vec![("lab-editor", "lab", None)],
    }
}

/// "Given the schema `ActionLab`": its registration and its user, before the content.
pub fn builder() -> TestAppBuilder {
    TestApp::builder().configure(configure).user(lab_editor())
}

/// "Given the schema `ActionLab`": an app with its content.
pub async fn app() -> TestApp {
    app_from(builder()).await
}

/// An app of `builder` (the registration and user of `ActionLab`, perhaps with more) with the
/// content and the token of `ActionLab`.
pub async fn app_from(builder: TestAppBuilder) -> TestApp {
    let app = builder.build().await;
    let mut seed = app.seed();
    seed.leaf(
        "lab.note",
        "note",
        None,
        SITE,
        "",
        json!({ "title": "Note" }),
        By::User("user.lab"),
    )
    .await;
    seed.token(
        "lab.token",
        "user.lab",
        "Lab token",
        LAB_TOKEN,
        json!({ "lab-en": ["view", "edit"] }),
        "2027-12-01T12:00:00Z",
        None,
    )
    .await;
    drop(seed);
    app
}

/// The identifier of `lab.note`.
pub fn note() -> LeafId {
    LeafId::from_uuid(fixture_id("lab.note")).expect("a fixture id is never nil")
}

/// The current version of `lab.note` on `lab-en`, read from committed storage.
pub async fn version(app: &TestApp) -> Version {
    app.storage()
        .head(note(), SITE)
        .await
        .expect("a read")
        .expect("lab.note exists on lab-en")
        .version
        .expect("lab.note has a working draft on lab-en")
}

/// `TouchNote` on `lab.note` (`lab-en`) with a mode.
pub fn touch(mode: TouchMode) -> TouchNote {
    TouchNote {
        leaf: note(),
        site: Handle::new(SITE).expect("a handle"),
        mode,
    }
}

// --- TouchNote ---------------------------------------------------------------------------------

/// What `TouchNote` does (actions.md 14).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TouchMode {
    /// Writes the working draft back with unchanged fields; the version grows by 1.
    #[default]
    Ok,
    /// Writes nothing: a no-op.
    Unchanged,
    /// Writes as `ok`, then returns an `Internal` error.
    FailAfterWrite,
    /// Writes as `ok`, then waits 2000 ms of real time before it returns.
    Sleep,
}

/// The test action `TouchNote` (wire name `note_touch`, command `oxleaf:note:touch`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TouchNote {
    pub leaf: LeafId,
    pub site: Handle,
    #[serde(default)]
    pub mode: TouchMode,
}

/// The output of `TouchNote`: the `LeafState` of actions.md 6.1.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LeafState {
    pub leaf: LeafId,
    pub site: String,
    pub version: Version,
    pub status: String,
    pub revision: u32,
}

impl LeafState {
    fn of(summary: &LeafSummary, version: Version) -> LeafState {
        LeafState {
            leaf: summary.id,
            site: summary.site.clone(),
            version,
            status: serde_json::to_value(summary.status)
                .ok()
                .and_then(|status| status.as_str().map(str::to_owned))
                .unwrap_or_default(),
            revision: summary.draft_revision.unwrap_or(summary.last_revision),
        }
    }
}

/// The event of `TouchNote`. Like Oxleaf's own events, it is also a framework event that a queued
/// listener can take (actions.md 9.1).
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    laravel::event::Event,
    laravel::queue::Queueable,
)]
pub struct NoteTouched {
    pub meta: EventMeta,
    pub leaf: LeafId,
    pub site: String,
    pub version: Version,
}

impl ContentEvent for NoteTouched {
    fn name(&self) -> &'static str {
        "NoteTouched"
    }

    fn meta(&self) -> &EventMeta {
        &self.meta
    }

    fn to_json(&self) -> Value {
        self.meta.json(
            "NoteTouched",
            json!({ "leaf": self.leaf, "site": self.site, "version": self.version }),
        )
    }
}

fn not_found(resource: &str, id: String) -> Error {
    Error::new(
        ErrorKind::NotFound,
        format!("There is no {resource} {id}."),
        ErrorData::NotFound {
            resource: resource.to_owned(),
            id: Some(id),
        },
    )
}

impl Action for TouchNote {
    type Output = LeafState;
    const META: ActionMeta = ActionMeta {
        name: "TouchNote",
        wire_name: "note_touch",
        audit_code: "updated",
        event: "NoteTouched",
        title: "Touch a note",
        description: "Writes the working draft of a note back unchanged, or fails or waits as \
                      `mode` says. A test action of the schema ActionLab.",
        needs: &[Permission::Leaf(LeafAction::Edit)],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// `edit` on the leaf on `site`; an unknown site or leaf is `NotFound`.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        authorize_note(self, cx).await
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafState>, Error> {
        touch_note(Self::META.name, self, Added::Nothing, cx).await
    }
}

/// `edit` on the leaf of a note action on its site; an unknown site or leaf is `NotFound`.
#[allow(
    clippy::result_large_err,
    reason = "the error of an action's step, as `Action` returns it"
)]
async fn authorize_note(note: &TouchNote, cx: &mut ActionCx<'_>) -> Result<(), Error> {
    if cx.sites().site(&note.site).is_none() {
        return Err(not_found("site", note.site.to_string()));
    }
    if cx.tx().head(note.leaf, &note.site).await?.is_none() {
        return Err(not_found("leaf", note.leaf.to_string()));
    }
    cx.access()
        .leaf(cx.principal(), LeafAction::Edit, note.leaf, &note.site)
        .await
}

/// The step `QueueNote` and `ProbeNote` add to `TouchNote`, right after the write and before the
/// mode takes effect (actions.md 14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Added {
    Nothing,
    /// Dispatches `LabNoteJob { leaf }`.
    Queue,
    /// Reads the leaf's version with a plain framework query and records it in [`PROBED`].
    Probe,
    /// Registers after-commit work that counts itself in [`LATE_RAN`] and fails.
    FailAfterCommit,
}

/// What `TouchNote` executes, as the action named `name`, with the step `added`.
#[allow(
    clippy::result_large_err,
    reason = "the error of an action's step, as `Action` returns it"
)]
async fn touch_note(
    name: &'static str,
    note: TouchNote,
    added: Added,
    cx: &mut ActionCx<'_>,
) -> Result<Outcome<LeafState>, Error> {
    let this = note;
    let stored = cx
        .tx()
        .load(this.leaf, &this.site, Variant::Draft)
        .await?
        .ok_or_else(|| not_found("leaf", this.leaf.to_string()))?;
    let summary = stored.summary;
    let current = summary.version.unwrap_or(Version::FIRST);
    if this.mode == TouchMode::Unchanged {
        return Ok(Outcome::unchanged(LeafState::of(&summary, current)));
    }
    let stamp = Stamp {
        actor: match *cx.principal().actor() {
            Actor::User { user } => StampActor::User(user),
            Actor::Token { token, .. } => StampActor::Token(token),
            Actor::System => StampActor::System,
        },
        source: cx.principal().source().into(),
        at: cx.now(),
        names: StampNames::default(),
    };
    // The same storage call `UpdateLeaf` writes the working draft with: a checked write.
    let version = cx
        .tx()
        .write_draft(
            this.leaf,
            &this.site,
            DraftWrite {
                expected: Some(current),
                document: stored.document,
                stamp,
            },
        )
        .await?;
    match added {
        Added::Nothing => {}
        Added::Queue => {
            LabNoteJob { leaf: this.leaf }
                .dispatch()
                .await
                .map_err(|error| internal(&format!("LabNoteJob was not dispatched: {error}")))?;
        }
        Added::Probe => {
            let read = probe(this.leaf, &this.site).await?;
            PROBED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(read);
        }
        Added::FailAfterCommit => {
            laravel::db::after_commit(|| async {
                LATE_RAN.fetch_add(1, Ordering::SeqCst);
                Err(laravel::Error::msg("LateNote's after-commit work fails"))
            })
            .await
            .map_err(|error| {
                internal(&format!(
                    "the after-commit work was not registered: {error}"
                ))
            })?;
        }
    }
    match this.mode {
        TouchMode::FailAfterWrite => {
            return Err(internal(&format!(
                "{name} failed after its write, as its mode asks."
            )));
        }
        TouchMode::Sleep => tokio::time::sleep(Duration::from_millis(2000)).await,
        TouchMode::Ok | TouchMode::Unchanged => {}
    }
    let event = NoteTouched {
        meta: EventMeta::new(name, cx.principal(), cx.now()),
        leaf: this.leaf,
        site: this.site.to_string(),
        version,
    };
    let audit = AuditDraft {
        target: Some(AuditTargetDraft {
            kind: TargetKind::Leaf,
            id: Some(this.leaf.as_uuid()),
            label: summary.title.clone(),
        }),
        site: Some(this.site.to_string()),
        site_group: Some(summary.site_group.clone()),
        details: json!({ "mode": this.mode }),
    };
    Ok(Outcome::changed(
        LeafState::of(&summary, version),
        audit,
        vec![Box::new(event)],
    ))
}

fn internal(message: &str) -> Error {
    Error::new(ErrorKind::Internal, message, ErrorData::None)
}

// --- QueueNote and ProbeNote ---------------------------------------------------------------------

/// The versions `ProbeNote` read, oldest first, failed dispatches included.
pub static PROBED: Mutex<Vec<i64>> = Mutex::new(Vec::new());

/// The working draft's version of `leaf` on `site`, read with a plain framework query on the
/// default connection: no transaction argument, not through `cx.tx()`.
#[allow(
    clippy::result_large_err,
    reason = "the error of an action's step, as `Action` returns it"
)]
async fn probe(leaf: LeafId, site: &Handle) -> Result<i64, Error> {
    let site = site.to_string();
    laravel::db::query!(
        "SELECT version FROM oxleaf_localizations WHERE leaf_id = {leaf} AND site = {site}"
    )
    .scalar::<i64>()
    .await
    .map_err(|error| internal(&format!("the probe failed: {error:#}")))?
    .ok_or_else(|| not_found("leaf", leaf.to_string()))
}

/// The queued job `QueueNote` dispatches; its `handle` does nothing.
#[derive(laravel::queue::Queueable)]
pub struct LabNoteJob {
    pub leaf: LeafId,
}

#[laravel::queue::job]
impl LabNoteJob {
    async fn handle(self) -> laravel::Result<()> {
        Ok(())
    }
}

/// The test action `QueueNote` (wire name `note_queue`): `TouchNote` that dispatches the framework
/// queued job `LabNoteJob { leaf }` right after its write (AC-ACTION-79).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QueueNote {
    pub leaf: LeafId,
    pub site: Handle,
    #[serde(default)]
    pub mode: TouchMode,
}

/// `QueueNote` on `lab.note` (`lab-en`) with a mode.
pub fn queue(mode: TouchMode) -> QueueNote {
    QueueNote {
        leaf: note(),
        site: Handle::new(SITE).expect("a handle"),
        mode,
    }
}

impl QueueNote {
    fn note(&self) -> TouchNote {
        TouchNote {
            leaf: self.leaf,
            site: self.site.clone(),
            mode: self.mode,
        }
    }
}

impl Action for QueueNote {
    type Output = LeafState;
    const META: ActionMeta = ActionMeta {
        name: "QueueNote",
        wire_name: "note_queue",
        title: "Touch a note and queue a job",
        description: "TouchNote that dispatches a queued job right after its write. A test \
                      action of the schema ActionLab.",
        cli: false,
        mcp: false,
        ..TouchNote::META
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        authorize_note(&self.note(), cx).await
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafState>, Error> {
        touch_note(Self::META.name, self.note(), Added::Queue, cx).await
    }
}

/// The test action `ProbeNote` (wire name `note_probe`): `TouchNote` that reads its leaf's version
/// with a plain framework query right after its write and records it in [`PROBED`]
/// (AC-ACTION-80).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProbeNote {
    pub leaf: LeafId,
    pub site: Handle,
    #[serde(default)]
    pub mode: TouchMode,
}

/// `ProbeNote` on `lab.note` (`lab-en`) with a mode.
pub fn probe_note(mode: TouchMode) -> ProbeNote {
    ProbeNote {
        leaf: note(),
        site: Handle::new(SITE).expect("a handle"),
        mode,
    }
}

impl ProbeNote {
    fn note(&self) -> TouchNote {
        TouchNote {
            leaf: self.leaf,
            site: self.site.clone(),
            mode: self.mode,
        }
    }
}

impl Action for ProbeNote {
    type Output = LeafState;
    const META: ActionMeta = ActionMeta {
        name: "ProbeNote",
        wire_name: "note_probe",
        title: "Touch a note and probe it",
        description: "TouchNote that reads its note's version with a plain query right after \
                      its write. A test action of the schema ActionLab.",
        cli: false,
        mcp: false,
        ..TouchNote::META
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        authorize_note(&self.note(), cx).await
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafState>, Error> {
        touch_note(Self::META.name, self.note(), Added::Probe, cx).await
    }
}

// --- LateNote ------------------------------------------------------------------------------------

/// How often the after-commit work of `LateNote` ran.
pub static LATE_RAN: AtomicUsize = AtomicUsize::new(0);

/// The test action `LateNote` (wire name `note_late`): `TouchNote` that registers after-commit
/// work with `db::after_commit` right after its write, which fails once it runs: another package's
/// after-commit work that fails after the commit (actions.md 3.4 step 10).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LateNote {
    pub leaf: LeafId,
    pub site: Handle,
}

/// `LateNote` on `lab.note` (`lab-en`).
pub fn late_note() -> LateNote {
    LateNote {
        leaf: note(),
        site: Handle::new(SITE).expect("a handle"),
    }
}

impl LateNote {
    fn note(&self) -> TouchNote {
        TouchNote {
            leaf: self.leaf,
            site: self.site.clone(),
            mode: TouchMode::Ok,
        }
    }
}

impl Action for LateNote {
    type Output = LeafState;
    const META: ActionMeta = ActionMeta {
        name: "LateNote",
        wire_name: "note_late",
        title: "Touch a note with failing after-commit work",
        description: "TouchNote that registers after-commit work which fails. A test action of \
                      the kit's own tests.",
        cli: false,
        mcp: false,
        ..TouchNote::META
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        authorize_note(&self.note(), cx).await
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafState>, Error> {
        touch_note(Self::META.name, self.note(), Added::FailAfterCommit, cx).await
    }
}

// --- LabClash and LabFlagClash -------------------------------------------------------------------

/// The test action `LabClash`: its struct name and wire name are those of `UpdateLeaf`, so
/// registering it beside `UpdateLeaf` (or twice) stops the boot. It writes nothing.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LabClash {
    pub leaf: LeafId,
}

impl Action for LabClash {
    type Output = ();
    const META: ActionMeta = ActionMeta {
        name: "UpdateLeaf",
        wire_name: "leaf_update",
        audit_code: "updated",
        event: "LeafUpdated",
        title: "Clash with UpdateLeaf",
        description: "A test action of the schema ActionLab whose names are those of UpdateLeaf.",
        needs: &[Permission::Leaf(LeafAction::Edit)],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, _cx: &mut ActionCx<'_>) -> Result<Outcome<()>, Error> {
        Ok(Outcome::unchanged(()))
    }
}

/// The test action `LabFlagClash` (`META.name` `ClashFlag`, wire name `flag_clash`, `cli` true):
/// its input has a field named `as`, which collides with a common flag of the generated CLI
/// commands (AC-CLI-28, whose boot check the CLI package of S-08 builds). It writes nothing.
#[allow(
    dead_code,
    reason = "AC-CLI-28 registers it once the CLI's boot check exists (S-08, the CLI package)"
)]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LabFlagClash {
    pub leaf: LeafId,
    #[serde(rename = "as")]
    pub r#as: String,
}

impl Action for LabFlagClash {
    type Output = ();
    const META: ActionMeta = ActionMeta {
        name: "ClashFlag",
        wire_name: "flag_clash",
        audit_code: "updated",
        event: "FlagClashed",
        title: "Clash with a common flag",
        description: "A test action of the schema ActionLab whose input field `as` collides \
                      with a common flag of the CLI.",
        needs: &[Permission::Leaf(LeafAction::Edit)],
        user_only: false,
        cli: true,
        mcp: false,
        destructive: false,
    };

    async fn authorize(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, _cx: &mut ActionCx<'_>) -> Result<Outcome<()>, Error> {
        Ok(Outcome::unchanged(()))
    }
}
