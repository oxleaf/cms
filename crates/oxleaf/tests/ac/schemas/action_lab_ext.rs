//! The schema `ActionLabExt`: `ActionLab` plus the test extension `Kit` and two more users.
//!
//! - Extension [`Kit`]: namespace `kit`, label "Kit" / "Kit", version `1.2.3`, the table
//!   `kit_stamps`; capabilities `kit.stamps.view` (install-wide, carried by a token with `view`)
//!   and `kit.stamps.manage` (install-wide, carried by a token with `edit`); audit codes
//!   `kit.stamp_created`, `kit.stamp_refunded`; target kind `kit.stamp`; message key
//!   `kit.label.required` ("Enter a label."); actions [`CreateStamp`] (`kit_stamp_create`) and
//!   [`RefundStamp`] (`kit_stamp_refund`, user only); read [`StampList`] (`kit_stamp_list`). Every
//!   label has English and Dutch.
//! - [`KitServiceProvider`] registers the framework migration `create_kit_stamps`
//!   (`kit_stamps`: `id` uuid primary key, `label` text, `refunded` boolean, `created_at`
//!   timestamp) and two test routes: `POST /__kit/webhook` with `{ "label": … }` dispatches
//!   `CreateStamp` as `Principal::extension::<Kit>()` and answers its output; `POST
//!   /__kit/raw-stamp` with `{ "label": … }` inserts a row with the query builder outside any action
//!   and answers 204 (it breaks the rule "state changes only through actions" on purpose).
//! - Roles: `lab-editor` (`view`, `edit`, `audit.view`, `kit.stamps.view`, `kit.stamps.manage`),
//!   `lab-admin` (`users.manage`), `lab-reader` (`view`, `kit.stamps.view`), `lab-none` (`view`).
//! - Users: `lab-editor` of `ActionLab`, `lab-reader` (role `lab-reader` on `lab`), `lab-nobody`
//!   (role `lab-none` on `lab`).
//! - Content and token: those of `ActionLab` (`lab.note`, `lab.token`).
//!
//! The variants the ACs name are [`KitWith`] with one of the `KIT_*` constants.

use oxleaf::action::{
    Action, ActionCx, ActionMeta, AuditDraft, AuditTargetDraft, ContentEvent, ErrorData, EventMeta,
    Outcome, Permission, Read, ReadCx, ReadMeta,
};
use oxleaf::audit::TargetKind;
use oxleaf::prelude::*;
use oxleaf::query::Page;
use oxleaf::schema::{FieldPath, Problem, Tier};
use oxleaf::testing::{SeedUser, TestApp, TestAppBuilder};
use oxleaf::{Error, ErrorKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::action_lab::{self, Note, SITE, TouchNote};

/// `kit.stamps.view`: install-wide, carried by a token with `view`.
pub const STAMPS_VIEW: ExtensionCapability =
    ExtensionCapability::install("kit.stamps.view").token_with(LeafAction::View);

/// `kit.stamps.manage`: install-wide, carried by a token with `edit`.
pub const STAMPS_MANAGE: ExtensionCapability =
    ExtensionCapability::install("kit.stamps.manage").token_with(LeafAction::Edit);

/// The test extension `Kit`.
pub type Kit = KitWith<KIT>;

/// `Kit` itself.
pub const KIT: u8 = 0;
/// A second type with the namespace `kit`.
pub const KIT_AGAIN: u8 = 1;
/// The namespace `Kit`.
pub const KIT_BAD_NAMESPACE: u8 = 2;
/// The namespace `users`.
pub const KIT_USERS_NAMESPACE: u8 = 3;
/// `CreateStamp` declared with the wire name `stamp_create`.
pub const KIT_WIRE_NAME: u8 = 4;
/// The read `kit_stamp_list` renamed `stamp_list`.
pub const KIT_READ_NAME: u8 = 5;
/// `CreateStamp` declared with the audit code `stamp_created`.
pub const KIT_AUDIT_CODE: u8 = 6;
/// `CreateStamp` whose audit draft names the target kind `kit.unregistered`.
pub const KIT_TARGET_KIND: u8 = 7;
/// The message key `label.required` registered besides.
pub const KIT_MESSAGE_KEY: u8 = 8;
/// The capability key `stamps.view` registered besides.
pub const KIT_CAPABILITY_KEY: u8 = 9;
/// The table `stamps` declared besides.
pub const KIT_TABLE_WITHOUT_NAMESPACE: u8 = 10;
/// The table `kit_Stamps` declared besides.
pub const KIT_TABLE_UPPER_CASE: u8 = 11;

/// `Kit` (`KitWith<KIT>`) and its variants: each `V` is another Rust type.
pub struct KitWith<const V: u8>;

impl<const V: u8> Extension for KitWith<V> {
    const NAMESPACE: &'static str = match V {
        KIT_BAD_NAMESPACE => "Kit",
        KIT_USERS_NAMESPACE => "users",
        _ => "kit",
    };
    const VERSION: &'static str = "1.2.3";

    fn label() -> Label {
        both("Kit")
    }

    fn register(ext: &mut ExtensionBuilder) {
        ext.table("kit_stamps");
        match V {
            KIT_TABLE_WITHOUT_NAMESPACE => {
                ext.table("stamps");
            }
            KIT_TABLE_UPPER_CASE => {
                ext.table("kit_Stamps");
            }
            _ => {}
        }
        ext.capability(STAMPS_VIEW, both("View stamps"))
            .capability(STAMPS_MANAGE, both("Manage stamps"));
        if V == KIT_CAPABILITY_KEY {
            ext.capability(
                ExtensionCapability::install("stamps.view"),
                both("View stamps"),
            );
        }
        ext.audit_code("kit.stamp_created", both("Created a stamp"))
            .audit_code("kit.stamp_refunded", both("Refunded a stamp"))
            .target_kind(TargetKind::extension("kit.stamp"), both("Stamp"))
            .message("kit.label.required", both("Enter a label."));
        if V == KIT_MESSAGE_KEY {
            ext.message("label.required", both("Enter a label."));
        }
        match V {
            KIT_WIRE_NAME => ext.action::<CreateStampWireName>(),
            KIT_AUDIT_CODE => ext.action::<CreateStampAuditCode>(),
            KIT_TARGET_KIND => ext.action::<CreateStampTargetKind>(),
            _ => ext.action::<CreateStamp>(),
        };
        ext.action::<RefundStamp>();
        match V {
            KIT_READ_NAME => ext.read::<StampListRenamed>(),
            _ => ext.read::<StampList>(),
        };
    }
}

/// A label whose Dutch text is the English one.
pub fn both(text: &str) -> Label {
    Label::new(text).with("nl", text)
}

/// The test provider of `Kit`: its migration `create_kit_stamps` and its test routes.
pub struct KitServiceProvider;

laravel::db::migrations!(fn kit_migrations = "tests/ac/schemas/migrations/kit");

impl laravel::foundation::ServiceProvider for KitServiceProvider {
    fn register(&self, app: &mut laravel::container::Registrar) {
        app.migrations().add(kit_migrations());
        app.routing().routes(|router| {
            router.post("/__kit/webhook", kit_webhook);
            router.post("/__kit/raw-stamp", kit_raw_stamp);
        });
    }
}

/// The `label` of a test route's JSON body.
fn body_label(body: &[u8]) -> Result<String, laravel::Error> {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| value["label"].as_str().map(str::to_owned))
        .ok_or_else(|| {
            let message = "The body is not a JSON object with a text `label`.";
            Error::new(
                ErrorKind::InvalidInput,
                message,
                ErrorData::InvalidInput {
                    issues: vec![oxleaf::action::InputIssue {
                        pointer: "/label".to_owned(),
                        code: "missing".to_owned(),
                        message: message.to_owned(),
                    }],
                },
            )
            .into_http()
        })
}

/// `POST /__kit/webhook`: what an extension's webhook handler does, dispatching `CreateStamp` as
/// the extension's own principal.
pub async fn kit_webhook(
    body: laravel::axum::body::Bytes,
) -> Result<laravel::http::Json<StampCreatedOutput>, laravel::Error> {
    let label = body_label(&body)?;
    let dispatcher = laravel::resolve::<oxleaf::action::Dispatcher>().await?;
    dispatcher
        .dispatch(
            &oxleaf::action::Principal::extension::<Kit>(),
            create(&label, StampMode::Ok),
        )
        .await
        .map(laravel::http::Json)
        .map_err(Error::into_http)
}

/// `POST /__kit/raw-stamp`: a write to `kit_stamps` outside any action.
pub async fn kit_raw_stamp(
    body: laravel::axum::body::Bytes,
) -> Result<laravel::http::Response, laravel::Error> {
    let label = body_label(&body)?;
    laravel::db::table("kit_stamps")
        .insert(laravel::db::values! {
            id: uuid::Uuid::new_v4(),
            label: label.as_str(),
            refunded: false,
            created_at: oxleaf::clock::now(),
        })
        .await?;
    Ok(laravel::http::Response::new("").with_status(204))
}

/// The registration of `ActionLabExt`.
pub fn configure(ox: &mut Oxleaf) {
    configure_with::<Kit>(ox);
}

/// `ActionLabExt` with the extension `E` in place of `Kit`.
pub fn configure_with<E: Extension>(ox: &mut Oxleaf) {
    lab_without_extension(ox);
    ox.extension::<E>();
}

/// `ActionLab` with the roles of `ActionLabExt`, without an extension.
pub fn lab_without_extension(ox: &mut Oxleaf) {
    ox.content_type::<Note>();
    ox.site_group("lab", |group| {
        group.site(SITE, |site| site.locale("en"));
        group.panels("Content", [Panel::tree("Notes").from("/")]);
    });
    ox.role(Role::new("lab-editor").allow([View, Edit]).capabilities([
        Capability::AuditView,
        STAMPS_VIEW.into(),
        STAMPS_MANAGE.into(),
    ]));
    ox.role(Role::new("lab-admin").capabilities([Capability::UsersManage]));
    ox.role(
        Role::new("lab-reader")
            .allow([View])
            .capabilities([STAMPS_VIEW.into()]),
    );
    ox.role(Role::new("lab-none").allow([View]));
    ox.action::<TouchNote>();
}

/// The user `lab-reader`: role `lab-reader` on `lab`.
pub fn lab_reader() -> SeedUser {
    SeedUser {
        name: "Lab-reader",
        email: "lab-reader@oxleaf.test",
        admin_language: "en",
        assignments: vec![("lab-reader", "lab", None)],
    }
}

/// The user `lab-nobody`: role `lab-none` on `lab`.
pub fn lab_nobody() -> SeedUser {
    SeedUser {
        name: "Lab-nobody",
        email: "lab-nobody@oxleaf.test",
        admin_language: "en",
        assignments: vec![("lab-none", "lab", None)],
    }
}

/// "Given `ActionLabExt` with `configure`": the registration, `Kit`'s provider and the users,
/// before the content.
pub fn builder_with(configure: fn(&mut Oxleaf)) -> TestAppBuilder {
    TestApp::builder()
        .configure(configure)
        .provider(KitServiceProvider)
        .user(action_lab::lab_editor())
        .user(lab_reader())
        .user(lab_nobody())
}

/// "Given the schema `ActionLabExt`": an app with the content and the token of `ActionLab`.
pub async fn app() -> TestApp {
    action_lab::app_from(builder_with(configure)).await
}

/// An app of `ActionLabExt` with the extension `E` in place of `Kit`, with its content.
pub async fn app_with<E: Extension>() -> TestApp {
    action_lab::app_from(builder_with(configure_with::<E>)).await
}

/// What `CreateStamp` does after its write.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum StampMode {
    /// Returns the stamp.
    #[default]
    Ok,
    /// Returns an `Internal` error after the write.
    FailAfterWrite,
}

/// The output of `CreateStamp`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StampCreatedOutput {
    pub stamp: String,
    pub label: String,
}

/// The event of `CreateStamp`.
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
pub struct StampCreated {
    pub meta: EventMeta,
    pub stamp: String,
    pub label: String,
}

impl ContentEvent for StampCreated {
    fn name(&self) -> &'static str {
        "StampCreated"
    }

    fn meta(&self) -> &EventMeta {
        &self.meta
    }

    fn to_json(&self) -> Value {
        self.meta.json(
            "StampCreated",
            json!({ "stamp": self.stamp, "label": self.label }),
        )
    }
}

/// The event of `RefundStamp`.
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
pub struct StampRefunded {
    pub meta: EventMeta,
    pub stamp: String,
}

impl ContentEvent for StampRefunded {
    fn name(&self) -> &'static str {
        "StampRefunded"
    }

    fn meta(&self) -> &EventMeta {
        &self.meta
    }

    fn to_json(&self) -> Value {
        self.meta
            .json("StampRefunded", json!({ "stamp": self.stamp }))
    }
}

/// The `META` of `CreateStamp`.
pub const CREATE_STAMP: ActionMeta = ActionMeta {
    name: "CreateStamp",
    wire_name: "kit_stamp_create",
    audit_code: "kit.stamp_created",
    event: "StampCreated",
    title: "Create a stamp",
    description: "Creates a stamp with a label. A test action of the extension Kit.",
    needs: &[Permission::Capability(Capability::Extension(STAMPS_MANAGE))],
    user_only: false,
    cli: true,
    mcp: true,
    destructive: false,
};

fn internal(message: &str) -> Error {
    Error::new(ErrorKind::Internal, message, ErrorData::None)
}

fn query_error(error: laravel::Error) -> Error {
    internal(&format!("a query on kit_stamps failed: {error:#}"))
}

/// `kit.stamps.manage`, through `Access`.
#[allow(
    clippy::result_large_err,
    reason = "the error of an action's step, as `Action` returns it"
)]
async fn authorize_manage(cx: &mut ActionCx<'_>) -> Result<(), Error> {
    cx.access()
        .capability(cx.principal(), STAMPS_MANAGE.into(), None)
        .await
}

/// An empty label is `ValidationFailed` with the problem `{ path: "label", key:
/// "kit.label.required" }`.
#[allow(
    clippy::result_large_err,
    reason = "the error of an action's step, as `Action` returns it"
)]
fn validate_label(label: &str) -> Result<(), Error> {
    if label.trim().is_empty() {
        return Err(Error::new(
            ErrorKind::ValidationFailed,
            "1 problem blocks saving.",
            ErrorData::ValidationFailed {
                problems: vec![Problem::new(
                    FieldPath::root().child("label"),
                    "kit.label.required",
                    Tier::Save,
                )],
            },
        ));
    }
    Ok(())
}

/// What `CreateStamp` executes, as the action `meta`, its audit target of the kind `kind`.
#[allow(
    clippy::result_large_err,
    reason = "the error of an action's step, as `Action` returns it"
)]
async fn create_stamp(
    meta: &ActionMeta,
    label: String,
    mode: StampMode,
    kind: TargetKind,
    cx: &mut ActionCx<'_>,
) -> Result<Outcome<StampCreatedOutput>, Error> {
    let stamp = uuid::Uuid::new_v4();
    laravel::db::table("kit_stamps")
        .insert(laravel::db::values! {
            id: stamp,
            label: label.as_str(),
            refunded: false,
            created_at: cx.now(),
        })
        .await
        .map_err(query_error)?;
    if mode == StampMode::FailAfterWrite {
        return Err(internal(&format!(
            "{} failed after its write, as its mode asks.",
            meta.name
        )));
    }
    let stamp_text = stamp.hyphenated().to_string();
    let event = StampCreated {
        meta: EventMeta::new(meta.name, cx.principal(), cx.now()),
        stamp: stamp_text.clone(),
        label: label.clone(),
    };
    let audit = AuditDraft {
        target: Some(AuditTargetDraft {
            kind,
            id: Some(stamp),
            label: label.clone(),
        }),
        site: None,
        site_group: None,
        details: json!({}),
    };
    Ok(Outcome::changed(
        StampCreatedOutput {
            stamp: stamp_text,
            label,
        },
        audit,
        vec![Box::new(event)],
    ))
}

/// Declares a variant of `CreateStamp`: the input struct with its `META` and the target kind of its
/// audit draft.
macro_rules! create_stamp {
    ($(#[$doc:meta])* $name:ident, $meta:expr, $kind:expr) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            pub label: String,
            #[serde(default)]
            pub mode: StampMode,
        }

        impl Action for $name {
            type Output = StampCreatedOutput;
            const META: ActionMeta = $meta;

            async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
                authorize_manage(cx).await
            }

            async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
                validate_label(&self.label)
            }

            async fn execute(
                self,
                cx: &mut ActionCx<'_>,
            ) -> Result<Outcome<StampCreatedOutput>, Error> {
                create_stamp(&Self::META, self.label, self.mode, $kind, cx).await
            }
        }
    };
}

create_stamp!(
    /// The action `CreateStamp` of `Kit` (wire name `kit_stamp_create`): inserts a stamp with the
    /// framework's query builder; with `fail_after_write` it then returns `Internal`.
    CreateStamp,
    CREATE_STAMP,
    TargetKind::extension("kit.stamp")
);

create_stamp!(
    /// `CreateStamp` declared with the wire name `stamp_create`.
    CreateStampWireName,
    ActionMeta {
        wire_name: "stamp_create",
        ..CREATE_STAMP
    },
    TargetKind::extension("kit.stamp")
);

create_stamp!(
    /// `CreateStamp` declared with the audit code `stamp_created`.
    CreateStampAuditCode,
    ActionMeta {
        audit_code: "stamp_created",
        ..CREATE_STAMP
    },
    TargetKind::extension("kit.stamp")
);

create_stamp!(
    /// `CreateStamp` whose audit draft names the target kind `kit.unregistered`.
    CreateStampTargetKind,
    CREATE_STAMP,
    TargetKind::extension("kit.unregistered")
);

/// The action `RefundStamp` of `Kit` (wire name `kit_stamp_refund`, user only, destructive): sets
/// `refunded` to true.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefundStamp {
    /// The stamp's identifier.
    #[schemars(with = "uuid::Uuid")]
    pub stamp: String,
}

/// A stamp's row.
#[derive(laravel::db::FromRow)]
struct StampRow {
    id: uuid::Uuid,
    label: String,
    refunded: bool,
}

impl Action for RefundStamp {
    type Output = StampCreatedOutput;
    const META: ActionMeta = ActionMeta {
        name: "RefundStamp",
        wire_name: "kit_stamp_refund",
        audit_code: "kit.stamp_refunded",
        event: "StampRefunded",
        title: "Refund a stamp",
        description: "Marks a stamp as refunded. A test action of the extension Kit.",
        needs: &[Permission::Capability(Capability::Extension(STAMPS_MANAGE))],
        user_only: true,
        cli: true,
        mcp: true,
        destructive: true,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        authorize_manage(cx).await
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<StampCreatedOutput>, Error> {
        let not_found = || {
            Error::new(
                ErrorKind::NotFound,
                format!("There is no stamp {}.", self.stamp),
                ErrorData::NotFound {
                    resource: "stamp".to_owned(),
                    id: Some(self.stamp.clone()),
                },
            )
        };
        let id = uuid::Uuid::parse_str(&self.stamp).map_err(|_| not_found())?;
        let row: StampRow = laravel::db::table("kit_stamps")
            .filter(laravel::db::col("id").eq(id))
            .first()
            .await
            .map_err(query_error)?
            .ok_or_else(not_found)?;
        laravel::db::table("kit_stamps")
            .filter(laravel::db::col("id").eq(id))
            .update(laravel::db::values! { refunded: true })
            .await
            .map_err(query_error)?;
        let event = StampRefunded {
            meta: EventMeta::new(Self::META.name, cx.principal(), cx.now()),
            stamp: self.stamp.clone(),
        };
        let audit = AuditDraft {
            target: Some(AuditTargetDraft {
                kind: TargetKind::extension("kit.stamp"),
                id: Some(row.id),
                label: row.label.clone(),
            }),
            site: None,
            site_group: None,
            details: json!({ "was_refunded": row.refunded }),
        };
        Ok(Outcome::changed(
            StampCreatedOutput {
                stamp: self.stamp,
                label: row.label,
            },
            audit,
            vec![Box::new(event)],
        ))
    }
}

/// One stamp as `kit_stamp_list` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct StampItem {
    pub stamp: String,
    pub label: String,
    pub refunded: bool,
}

/// The number of stamps on one page of `kit_stamp_list`.
const PER_PAGE: u32 = 50;

/// The `META` of `kit_stamp_list`.
pub const STAMP_LIST: ReadMeta = ReadMeta {
    name: "kit_stamp_list",
    struct_name: "StampList",
    title: "List stamps",
    description: "Lists the stamps, oldest first, 50 per page. A test read of the extension Kit.",
    needs: &[Permission::Capability(Capability::Extension(STAMPS_VIEW))],
    user_only: false,
    cli: true,
    mcp: true,
};

/// One page of the stamps, oldest first, for a principal that holds `kit.stamps.view`.
#[allow(
    clippy::result_large_err,
    reason = "the error of a read, as `Read` returns it"
)]
async fn list_stamps(page: u32, cx: &ReadCx<'_>) -> Result<Page<StampItem>, Error> {
    cx.access()
        .capability(cx.principal(), STAMPS_VIEW.into(), None)
        .await?;
    let page = page.max(1);
    let total = laravel::db::table("kit_stamps")
        .count()
        .await
        .map_err(query_error)?;
    let rows: Vec<StampRow> = laravel::db::table("kit_stamps")
        .order_by(laravel::db::col("created_at").asc())
        .order_by(laravel::db::col("id").asc())
        .limit(u64::from(PER_PAGE))
        .offset(u64::from(page - 1) * u64::from(PER_PAGE))
        .get()
        .await
        .map_err(query_error)?;
    Ok(Page {
        items: rows
            .into_iter()
            .map(|row| StampItem {
                stamp: row.id.hyphenated().to_string(),
                label: row.label,
                refunded: row.refunded,
            })
            .collect(),
        total,
        page,
        per_page: PER_PAGE,
    })
}

/// The read `kit_stamp_list` of `Kit`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StampList {
    #[serde(default = "first_page")]
    pub page: u32,
}

/// `kit_stamp_list` renamed `stamp_list`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StampListRenamed {
    #[serde(default = "first_page")]
    pub page: u32,
}

fn first_page() -> u32 {
    1
}

impl Read for StampList {
    type Output = Page<StampItem>;
    const META: ReadMeta = STAMP_LIST;

    async fn run(self, cx: &ReadCx<'_>) -> Result<Page<StampItem>, Error> {
        list_stamps(self.page, cx).await
    }
}

impl Read for StampListRenamed {
    type Output = Page<StampItem>;
    const META: ReadMeta = ReadMeta {
        name: "stamp_list",
        ..STAMP_LIST
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<Page<StampItem>, Error> {
        list_stamps(self.page, cx).await
    }
}

/// `CreateStamp` with a label and a mode.
pub fn create(label: &str, mode: StampMode) -> CreateStamp {
    CreateStamp {
        label: label.to_owned(),
        mode,
    }
}

/// The labels of the rows of `kit_stamps`, in label order.
pub async fn stamp_labels(app: &TestApp) -> Vec<String> {
    app.database()
        .query("SELECT label FROM kit_stamps ORDER BY label", &[])
        .await
        .into_iter()
        .map(|row| row["label"].as_str().expect("a text label").to_owned())
        .collect()
}
