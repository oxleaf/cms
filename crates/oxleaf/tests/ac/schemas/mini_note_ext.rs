//! The schema `MiniNoteExt`: `MiniNote` plus the test extension `Gate` and its provider.
//!
//! - Extension [`Gate`]: namespace `gate`, label "Gate" / "Gate"; capabilities
//!   `gate.reports.view` (install-wide, carried by a token with `view`), `gate.reports.manage`
//!   (install-wide, carried by a token with `edit`), `gate.pages.publish` (scoped, carried by a
//!   token with `publish`), `gate.secrets` (install-wide, no token carries it); audit code
//!   `gate.report_filed` ("Filed report"); target kind `gate.report` ("Report"); the table
//!   `gate_reports`; action [`FileReport`] (`gate_report_file`). Every label has English and
//!   Dutch.
//! - [`GateServiceProvider`] registers the framework migration `create_gate_reports`
//!   (`gate_reports`: `id` uuid, `title` text).
//! - Roles, in this order: `manager` as in `MiniNote` plus `gate.reports.view`,
//!   `gate.reports.manage`, `gate.secrets`; `pub-only` plus `gate.pages.publish`; `edit-only`;
//!   `admin-all` (every leaf action, `all_capabilities`), assigned to nobody.
//! - Users and content: as in `MiniNote`.
//!
//! The variants the ACs name are [`GateWith`] with one of the `GATE_*` constants, and the roles of
//! [`roles_with_unknown_capability`].

use oxleaf::action::{
    Action, ActionCx, ActionMeta, AuditDraft, AuditTargetDraft, ContentEvent, ErrorData, EventMeta,
    Outcome, Permission,
};
use oxleaf::audit::TargetKind;
use oxleaf::prelude::*;
use oxleaf::testing::{TestApp, TestAppBuilder};
use oxleaf::{Error, ErrorKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::action_lab_ext::both;
use super::mini_note;

/// `gate.reports.view`: install-wide, carried by a token with `view`.
pub const REPORTS_VIEW: ExtensionCapability =
    ExtensionCapability::install("gate.reports.view").token_with(LeafAction::View);
/// `gate.reports.manage`: install-wide, carried by a token with `edit`.
pub const REPORTS_MANAGE: ExtensionCapability =
    ExtensionCapability::install("gate.reports.manage").token_with(LeafAction::Edit);
/// `gate.pages.publish`: scoped, carried by a token with `publish`.
pub const PAGES_PUBLISH: ExtensionCapability =
    ExtensionCapability::scoped("gate.pages.publish").token_with(LeafAction::Publish);
/// `gate.secrets`: install-wide, carried by no token.
pub const SECRETS: ExtensionCapability = ExtensionCapability::install("gate.secrets");

/// The test extension `Gate`.
pub type Gate = GateWith<GATE>;

/// `Gate` itself.
pub const GATE: u8 = 0;
/// The capability `ExtensionCapability::install("reports.view")` declared besides.
pub const GATE_CAPABILITY_WITHOUT_NAMESPACE: u8 = 1;
/// The capability `ExtensionCapability::install("gate.Reports")` declared besides.
pub const GATE_CAPABILITY_UPPER_CASE: u8 = 2;
/// The audit code `report_filed` declared besides.
pub const GATE_AUDIT_CODE_WITHOUT_NAMESPACE: u8 = 3;
/// The target kind `gate.report` declared twice.
pub const GATE_TARGET_KIND_TWICE: u8 = 4;
/// The target kind `gate.Report` declared besides.
pub const GATE_TARGET_KIND_UPPER_CASE: u8 = 5;

/// `Gate` (`GateWith<GATE>`) and its variants: each `V` is another Rust type.
pub struct GateWith<const V: u8>;

impl<const V: u8> Extension for GateWith<V> {
    const NAMESPACE: &'static str = "gate";
    const VERSION: &'static str = "0.1.0";

    fn label() -> Label {
        both("Gate")
    }

    fn register(ext: &mut ExtensionBuilder) {
        ext.table("gate_reports")
            .capability(REPORTS_VIEW, both("View reports"))
            .capability(REPORTS_MANAGE, both("Manage reports"))
            .capability(PAGES_PUBLISH, both("Publish pages"))
            .capability(SECRETS, both("See secrets"));
        match V {
            GATE_CAPABILITY_WITHOUT_NAMESPACE => {
                ext.capability(
                    ExtensionCapability::install("reports.view"),
                    both("Reports"),
                );
            }
            GATE_CAPABILITY_UPPER_CASE => {
                ext.capability(
                    ExtensionCapability::install("gate.Reports"),
                    both("Reports"),
                );
            }
            _ => {}
        }
        ext.audit_code("gate.report_filed", both("Filed report"));
        if V == GATE_AUDIT_CODE_WITHOUT_NAMESPACE {
            ext.audit_code("report_filed", both("Filed report"));
        }
        ext.target_kind(TargetKind::extension("gate.report"), both("Report"));
        match V {
            GATE_TARGET_KIND_TWICE => {
                ext.target_kind(TargetKind::extension("gate.report"), both("Report"));
            }
            GATE_TARGET_KIND_UPPER_CASE => {
                ext.target_kind(TargetKind::extension("gate.Report"), both("Report"));
            }
            _ => {}
        }
        ext.action::<FileReport>();
    }
}

/// The test provider of `Gate`: its migration `create_gate_reports`.
pub struct GateServiceProvider;

laravel::db::migrations!(fn gate_migrations = "tests/ac/schemas/migrations/gate");

impl laravel::foundation::ServiceProvider for GateServiceProvider {
    fn register(&self, app: &mut laravel::container::Registrar) {
        app.migrations().add(gate_migrations());
    }
}

/// The roles of `MiniNoteExt`, in registration order.
pub fn roles() -> Vec<Role> {
    vec![
        mini_note::manager().capabilities([
            REPORTS_VIEW.into(),
            REPORTS_MANAGE.into(),
            SECRETS.into(),
        ]),
        Role::new("pub-only")
            .allow([View, Edit, Publish])
            .capabilities([PAGES_PUBLISH.into()]),
        Role::new("edit-only").allow([Edit]),
        Role::new("admin-all")
            .allow(LeafAction::ALL)
            .all_capabilities(),
    ]
}

/// The roles of `MiniNoteExt` with `pub-only` declared with
/// `ExtensionCapability::install("gate.nope")`, which no extension declares.
pub fn roles_with_unknown_capability() -> Vec<Role> {
    let mut roles = roles();
    roles[1] = Role::new("pub-only")
        .allow([View, Edit, Publish])
        .capabilities([
            PAGES_PUBLISH.into(),
            ExtensionCapability::install("gate.nope").into(),
        ]);
    roles
}

/// The registration of `MiniNoteExt`.
pub fn configure(ox: &mut Oxleaf) {
    configure_with::<Gate>(ox, roles());
}

/// `MiniNoteExt` with the extension `E` in place of `Gate` and the given roles.
pub fn configure_with<E: Extension>(ox: &mut Oxleaf, roles: Vec<Role>) {
    mini_note::with_roles(ox, roles);
    ox.extension::<E>();
}

/// "Given `MiniNoteExt` with `configure`": the registration, `Gate`'s provider and the users of
/// `MiniNote`, before the content.
pub fn builder_with(configure: impl Fn(&mut Oxleaf) + Send + Sync + 'static) -> TestAppBuilder {
    TestApp::builder()
        .configure(configure)
        .provider(GateServiceProvider)
        .user(mini_note::mia())
        .user(mini_note::pat())
        .user(mini_note::ed())
}

/// "Given the schema `MiniNoteExt`": the app with the content of `MiniNote`.
pub async fn build() -> TestApp {
    let app = builder_with(configure).build().await;
    mini_note::content(&app).await;
    app
}

/// The output of `FileReport`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ReportFiledOutput {
    pub report: String,
    pub title: String,
}

/// The event of `FileReport`.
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
pub struct ReportFiled {
    pub meta: EventMeta,
    pub report: String,
}

impl ContentEvent for ReportFiled {
    fn name(&self) -> &'static str {
        "ReportFiled"
    }

    fn meta(&self) -> &EventMeta {
        &self.meta
    }

    fn to_json(&self) -> Value {
        self.meta
            .json("ReportFiled", json!({ "report": self.report }))
    }
}

/// The action `FileReport` of `Gate` (wire name `gate_report_file`): writes one row into
/// `gate_reports`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileReport {
    pub title: String,
}

impl Action for FileReport {
    type Output = ReportFiledOutput;
    const META: ActionMeta = ActionMeta {
        name: "FileReport",
        wire_name: "gate_report_file",
        audit_code: "gate.report_filed",
        event: "ReportFiled",
        title: "File a report",
        description: "Files a report with a title. A test action of the extension Gate.",
        needs: &[Permission::Capability(Capability::Extension(
            REPORTS_MANAGE,
        ))],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        cx.access()
            .capability(cx.principal(), REPORTS_MANAGE.into(), None)
            .await
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<ReportFiledOutput>, Error> {
        let report = uuid::Uuid::new_v4();
        laravel::db::table("gate_reports")
            .insert(laravel::db::values! { id: report, title: self.title.as_str() })
            .await
            .map_err(|error| {
                Error::new(
                    ErrorKind::Internal,
                    format!("the insert into gate_reports failed: {error:#}"),
                    ErrorData::None,
                )
            })?;
        let text = report.hyphenated().to_string();
        let event = ReportFiled {
            meta: EventMeta::new(Self::META.name, cx.principal(), cx.now()),
            report: text.clone(),
        };
        let audit = AuditDraft {
            target: Some(AuditTargetDraft {
                kind: TargetKind::extension("gate.report"),
                id: Some(report),
                label: self.title.clone(),
            }),
            site: None,
            site_group: None,
            details: json!({}),
        };
        Ok(Outcome::changed(
            ReportFiledOutput {
                report: text,
                title: self.title,
            },
            audit,
            vec![Box::new(event)],
        ))
    }
}
