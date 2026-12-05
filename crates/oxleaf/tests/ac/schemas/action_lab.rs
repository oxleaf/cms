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
//! [`LabClash`] and [`LabFlagClash`] are the two further test actions of actions.md 14; only the
//! tests that need them register them.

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
        if cx.sites().site(&self.site).is_none() {
            return Err(not_found("site", self.site.to_string()));
        }
        if cx.tx().head(self.leaf, &self.site).await?.is_none() {
            return Err(not_found("leaf", self.leaf.to_string()));
        }
        cx.access()
            .leaf(cx.principal(), LeafAction::Edit, self.leaf, &self.site)
            .await
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafState>, Error> {
        let stored = cx
            .tx()
            .load(self.leaf, &self.site, Variant::Draft)
            .await?
            .ok_or_else(|| not_found("leaf", self.leaf.to_string()))?;
        let summary = stored.summary;
        let current = summary.version.unwrap_or(Version::FIRST);
        if self.mode == TouchMode::Unchanged {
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
                self.leaf,
                &self.site,
                DraftWrite {
                    expected: Some(current),
                    document: stored.document,
                    stamp,
                },
            )
            .await?;
        match self.mode {
            TouchMode::FailAfterWrite => {
                return Err(Error::new(
                    ErrorKind::Internal,
                    "TouchNote failed after its write, as its mode asks.",
                    ErrorData::None,
                ));
            }
            TouchMode::Sleep => tokio::time::sleep(Duration::from_millis(2000)).await,
            TouchMode::Ok | TouchMode::Unchanged => {}
        }
        let event = NoteTouched {
            meta: EventMeta::new(Self::META.name, cx.principal(), cx.now()),
            leaf: self.leaf,
            site: self.site.to_string(),
            version,
        };
        let audit = AuditDraft {
            target: Some(AuditTargetDraft {
                kind: TargetKind::Leaf,
                id: Some(self.leaf.as_uuid()),
                label: summary.title.clone(),
            }),
            site: Some(self.site.to_string()),
            site_group: Some(summary.site_group.clone()),
            details: json!({ "mode": self.mode }),
        };
        Ok(Outcome::changed(
            LeafState::of(&summary, version),
            audit,
            vec![Box::new(event)],
        ))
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
