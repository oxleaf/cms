//! A small shop extension, written only against Oxleaf's public API, in the shape a commerce
//! extension has: [`Shop`] registers variants per leaf (a table of its own, three actions, two
//! reads, two capabilities, three audit codes, a target kind, its messages, an admin resource and
//! two leaf slots), and [`ShopServiceProvider`] registers the migration of its table.
//!
//! A site registers both:
//!
//! ```ignore
//! // src/oxleaf.rs
//! ox.extension::<fixture_extension::Shop>();
//! // src/app.rs, after OxleafServiceProvider
//! providers.add(fixture_extension::ShopServiceProvider);
//! ```

#![allow(
    clippy::result_large_err,
    reason = "the steps of actions and reads answer oxleaf::Error, whose fields are Oxleaf's public API"
)]

use laravel::container::Registrar;
use laravel::db::{FromRow, col};
use laravel::foundation::ServiceProvider;
use laravel::time::Timestamp;
use oxleaf::action::{
    Action, ActionCx, ActionMeta, AuditDraft, AuditTargetDraft, ContentEvent, ErrorData, EventMeta,
    InputIssue, Outcome, Permission, Read, ReadCx, ReadMeta,
};
use oxleaf::admin::resource::{
    Column, Confirm, Control, Detail, FieldLimits, Filter, Form, FormField, LeafSlot, Options, Ref,
    Resource, Section, Success, Table, Text, Then, Tone,
};
use oxleaf::audit::{ActorKind, ActorRef, AuditCode, AuditList, AuditLog, TargetKind};
use oxleaf::auth::{Capability, ExtensionCapability, LeafAction};
use oxleaf::id::LeafId;
use oxleaf::query::Page;
use oxleaf::schema::{FieldPath, FieldType, Label, Problem, Tier};
use oxleaf::storage::{StorageRead, Version};
use oxleaf::{Error, ErrorKind, Extension, action::ExtensionBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

laravel::db::migrations!(fn migrations = "database/migrations");

/// The framework provider of the shop: the migration of `shop_variants`.
pub struct ShopServiceProvider;

impl ServiceProvider for ShopServiceProvider {
    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());
    }
}

/// The shop's table.
const TABLE: &str = "shop_variants";

/// `shop.variants.view`: install-wide, carried by an agent token that may view leaves.
pub const VIEW: ExtensionCapability =
    ExtensionCapability::install("shop.variants.view").token_with(LeafAction::View);
/// `shop.variants.manage`: install-wide, carried by an agent token that may edit leaves.
pub const MANAGE: ExtensionCapability =
    ExtensionCapability::install("shop.variants.manage").token_with(LeafAction::Edit);

/// The audit target kind of a variant; its label is the SKU.
const VARIANT_KIND: &str = "shop.variant";

/// The shop extension: namespace `shop`.
pub struct Shop;

impl Extension for Shop {
    const NAMESPACE: &'static str = "shop";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    fn label() -> Label {
        both("Shop", "Winkel")
    }

    fn register(ext: &mut ExtensionBuilder) {
        register(ext, ("Variants", "Varianten").into());
    }
}

/// Registers everything [`Shop`] registers, its resource labelled `label`: for an extension that
/// is the shop under another resource label.
pub fn register(ext: &mut ExtensionBuilder, label: Text) {
    ext.table(TABLE)
        .capability(VIEW, both("View variants", "Varianten bekijken"))
        .capability(MANAGE, both("Manage variants", "Varianten beheren"))
        .audit_code(
            "shop.variant_created",
            both("Created variant", "Variant toegevoegd"),
        )
        .audit_code(
            "shop.variant_updated",
            both("Updated variant", "Variant bijgewerkt"),
        )
        .audit_code(
            "shop.variant_deleted",
            both("Deleted variant", "Variant verwijderd"),
        )
        .target_kind(
            TargetKind::extension(VARIANT_KIND),
            both("Variant", "Variant"),
        )
        .message(
            SKU_TAKEN,
            both("This SKU is already used.", "Deze SKU is al in gebruik."),
        )
        .message(
            SKU_INVALID,
            both(
                "Use 3 to 32 capitals, digits and hyphens.",
                "Gebruik 3 tot 32 hoofdletters, cijfers en streepjes.",
            ),
        )
        .message(
            PRICE_NEGATIVE,
            both("Enter 0 or more.", "Vul 0 of meer in."),
        )
        .action::<CreateVariant>()
        .action::<UpdateVariant>()
        .action::<DeleteVariant>()
        .read::<VariantList>()
        .read::<VariantGet>()
        .resource(variants(label))
        .leaf_slot(
            LeafSlot::tab("variants", ("Variants", "Varianten"))
                .content_types(&["article"])
                .resource("variants"),
        )
        .leaf_slot(
            LeafSlot::card("variant-card", ("Variants", "Varianten"))
                .content_types(&["page"])
                .resource("variants")
                .limit(3),
        );
}

fn both(english: &str, dutch: &str) -> Label {
    Label::new(english).with("nl", dutch)
}

/// The resource `shop.variants`.
fn variants(label: Text) -> Resource {
    let view = [Permission::Capability(Capability::Extension(VIEW))];
    let delete = |variant: Ref| {
        Control::dispatch("shop_variant_delete", ("Delete", "Verwijderen"))
            .input("variant", variant)
            .confirm(
                Confirm::new(("Delete {sku}?", "{sku} verwijderen?"))
                    .confirm_label(("Delete", "Verwijderen"))
                    .danger(),
            )
    };
    Resource::new("variants", label)
        .singular(("Variant", "Variant"))
        .needs(view)
        .title("sku")
        .audit_target(TargetKind::extension(VARIANT_KIND))
        .index(
            Table::read("shop_variant_list")
                .search(("Search variants", "Varianten zoeken"))
                .column(
                    Column::text("sku", ("SKU", "SKU"))
                        .sortable("sku")
                        .link_to_detail(),
                )
                .column(Column::text("label", ("Label", "Label")))
                .column(Column::number("price", ("Price", "Prijs")).sortable("price"))
                .column(
                    Column::badge("active", ("Status", "Status"))
                        .tone("true", Tone::Success, ("Active", "Actief"))
                        .tone("false", Tone::Neutral, ("Inactive", "Inactief")),
                )
                .column(Column::datetime("updated_at", ("Updated", "Bijgewerkt")))
                .filter(Filter::radio(
                    "active",
                    ("Status", "Status"),
                    Options::Fixed(vec![
                        ("", ("All", "Alle").into()),
                        ("true", ("Active", "Actief").into()),
                        ("false", ("Inactive", "Inactief").into()),
                    ]),
                ))
                .sort(["sku", "price"], "sku")
                .header_control(Control::create().label(("Add variant", "Variant toevoegen")))
                .row_control(edit(Ref::Row("id")))
                .row_control(delete(Ref::Row("id")).success(Success::new().then(Then::RemoveRow)))
                .empty(("No variants yet.", "Nog geen varianten."))
                .filtered_empty((
                    "No variants match these filters.",
                    "Geen varianten voldoen aan deze filters.",
                )),
        )
        .create(
            Form::create("shop_variant_create")
                .dialog(("Add variant", "Variant toevoegen"))
                .field(
                    FormField::of(FieldType::Relation, "leaf", ("Leaf", "Item"))
                        .required()
                        .relation(&["article"]),
                )
                .field(
                    FormField::of(FieldType::Text, "sku", ("SKU", "SKU"))
                        .required()
                        .limits(FieldLimits::new().max_length(32)),
                )
                .field(
                    FormField::of(FieldType::Text, "label", ("Label", "Label"))
                        .limits(FieldLimits::new().max_length(80)),
                )
                .field(
                    FormField::of(FieldType::Number, "price", ("Price", "Prijs"))
                        .required()
                        .limits(FieldLimits::new().min(0.0).integer()),
                )
                .field(
                    FormField::of(FieldType::Boolean, "active", ("Active", "Actief"))
                        .default(json!(true)),
                )
                .submit(("Create", "Toevoegen"))
                .success(Success::new()),
        )
        .detail(
            Detail::read("shop_variant_get", "variant")
                .header_control(edit(Ref::Record("id")))
                .header_control(
                    delete(Ref::Record("id")).success(Success::new().then(Then::ToIndex)),
                )
                .section(Section::Fields {
                    heading: None,
                    columns: vec![
                        Column::text("label", ("Label", "Label")),
                        Column::number("price", ("Price", "Prijs")),
                        Column::badge("active", ("Status", "Status"))
                            .tone("true", Tone::Success, ("Active", "Actief"))
                            .tone("false", Tone::Neutral, ("Inactive", "Inactief")),
                        Column::text("leaf_title", ("Leaf", "Item")),
                        Column::datetime("updated_at", ("Updated", "Bijgewerkt")),
                    ],
                }),
        )
}

/// "Edit": the update form as a dialog, for the variant `variant` refers to.
fn edit(variant: Ref) -> Control {
    Control::dispatch("shop_variant_update", ("Edit", "Bewerken"))
        .input("variant", variant)
        .form(
            Form::update("shop_variant_update")
                .dialog(("Edit variant", "Variant bewerken"))
                .version("version")
                .field(
                    FormField::of(FieldType::Text, "label", ("Label", "Label"))
                        .limits(FieldLimits::new().max_length(80)),
                )
                .field(
                    FormField::of(FieldType::Number, "price", ("Price", "Prijs"))
                        .required()
                        .limits(FieldLimits::new().min(0.0).integer()),
                )
                .field(FormField::of(
                    FieldType::Boolean,
                    "active",
                    ("Active", "Actief"),
                ))
                .submit(("Save", "Opslaan")),
        )
}

// --- the messages ---

const SKU_TAKEN: &str = "shop.sku.taken";
const SKU_INVALID: &str = "shop.sku.invalid";
const PRICE_NEGATIVE: &str = "shop.price.negative";

// --- the rows ---

/// A row of `shop_variants`.
#[derive(FromRow)]
struct VariantRow {
    id: laravel::str::Uuid,
    leaf_id: laravel::str::Uuid,
    sku: String,
    label: String,
    price: i64,
    active: bool,
    version: i64,
    updated_at: Option<Timestamp>,
}

/// One variant: a row of `shop_variant_list` and the output of the actions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Variant {
    /// The variant's identifier.
    pub id: String,
    /// The leaf it belongs to.
    pub leaf: String,
    /// The stock keeping unit: 3 to 32 capitals, digits and hyphens, unique.
    pub sku: String,
    /// The label; empty when it has none.
    pub label: String,
    /// The price in minor units.
    pub price: i64,
    /// Whether it is for sale.
    pub active: bool,
    /// The number of saves of the variant, from 1.
    pub version: i64,
    /// When it was last saved.
    #[schemars(with = "String")]
    pub updated_at: Option<Timestamp>,
}

impl From<VariantRow> for Variant {
    fn from(row: VariantRow) -> Variant {
        Variant {
            id: row.id.hyphenated().to_string(),
            leaf: row.leaf_id.hyphenated().to_string(),
            sku: row.sku,
            label: row.label,
            price: row.price,
            active: row.active,
            version: row.version,
            updated_at: row.updated_at,
        }
    }
}

#[allow(clippy::needless_pass_by_value, reason = "used as a map_err callback")]
fn query_error(error: laravel::Error) -> Error {
    Error::new(
        ErrorKind::Internal,
        format!("a query on {TABLE} failed: {error:#}"),
        ErrorData::None,
    )
}

fn storage_error(error: oxleaf::storage::StorageError) -> Error {
    Error::new(
        ErrorKind::Internal,
        format!("a storage read failed: {error}"),
        ErrorData::None,
    )
}

fn not_found(resource: &str, id: &str) -> Error {
    Error::new(
        ErrorKind::NotFound,
        format!("No {resource} {id}."),
        ErrorData::NotFound {
            resource: resource.to_owned(),
            id: Some(id.to_owned()),
        },
    )
}

/// An `invalid_input` error for one member of the input.
fn invalid(member: &str, message: &str) -> Error {
    Error::new(
        ErrorKind::InvalidInput,
        message.to_owned(),
        ErrorData::InvalidInput {
            issues: vec![InputIssue {
                pointer: format!("/{member}"),
                code: "format".to_owned(),
                message: message.to_owned(),
            }],
        },
    )
}

/// The identifier of a variant, or `invalid_input` on `member`.
fn variant_id(text: &str, member: &str) -> Result<laravel::str::Uuid, Error> {
    text.parse::<laravel::str::Uuid>()
        .map_err(|_| invalid(member, "The variant is not a UUID."))
}

/// The row of a variant, or `not_found`.
async fn find(id: laravel::str::Uuid, text: &str) -> Result<VariantRow, Error> {
    laravel::db::table(TABLE)
        .filter(col("id").eq(id))
        .first()
        .await
        .map_err(query_error)?
        .ok_or_else(|| not_found("variant", text))
}

/// `stale_version` for a save based on another version than the one `row` holds, naming who
/// saved it last.
async fn stale(id: laravel::str::Uuid, row: &VariantRow) -> Error {
    let current = u64::try_from(row.version)
        .ok()
        .and_then(Version::new)
        .unwrap_or(Version::FIRST);
    let actor = last_actor(id, row.updated_at).await;
    let at = row.updated_at.unwrap_or_else(oxleaf::clock::now);
    Error::new(
        ErrorKind::StaleVersion,
        format!("The variant is at version {current}."),
        ErrorData::StaleVersion {
            current_version: current,
            actor,
            at,
        },
    )
}

/// `not_found` unless the leaf exists, is not in the trash, and the principal may edit it on a
/// site of its group. `localizations` answers for every leaf without a permission check, so the
/// answer for a leaf the principal may not edit is the one for a missing leaf.
async fn editable_leaf(cx: &mut ActionCx<'_>, leaf: LeafId) -> Result<(), Error> {
    let localizations = cx.tx().localizations(leaf).await.map_err(storage_error)?;
    let missing = || not_found("leaf", &leaf.to_string());
    if localizations.is_empty()
        || localizations
            .iter()
            .any(|summary| summary.trashed_in.is_some())
    {
        return Err(missing());
    }
    for summary in &localizations {
        if cx
            .access()
            .leaf(cx.principal(), LeafAction::Edit, leaf, &summary.site)
            .await
            .is_ok()
        {
            return Ok(());
        }
    }
    Err(missing())
}

/// The problems of the values of a create or an update, as `validation_failed`.
fn validation_failed(problems: Vec<Problem>) -> Error {
    let message = match problems.len() {
        1 => "1 problem blocks saving.".to_owned(),
        n => format!("{n} problems block saving."),
    };
    Error::new(
        ErrorKind::ValidationFailed,
        message,
        ErrorData::ValidationFailed { problems },
    )
}

fn problem(member: &str, key: &str) -> Problem {
    Problem::new(FieldPath::from(member), key, Tier::Save)
}

/// Whether a SKU has the form `^[A-Z0-9-]{3,32}$`.
fn sku_form(sku: &str) -> bool {
    (3..=32).contains(&sku.len())
        && sku
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'-')
}

/// The problems of a label and a price.
fn value_problems(label: Option<&str>, price: Option<i64>) -> Vec<Problem> {
    let mut problems = Vec::new();
    if let Some(label) = label
        && label.chars().count() > 80
    {
        let mut too_long = problem("label", "validation.maxLength");
        too_long.args.insert("max".to_owned(), json!(80));
        problems.push(too_long);
    }
    if price.is_some_and(|price| price < 0) {
        problems.push(problem("price", PRICE_NEGATIVE));
    }
    problems
}

/// Who saved a variant last: the actor of its newest audit entry at `at`, else the system actor.
async fn last_actor(variant: laravel::str::Uuid, at: Option<Timestamp>) -> ActorRef {
    let system = ActorRef {
        kind: ActorKind::System,
        user: None,
        name: None,
        token: None,
        token_name: None,
        namespace: None,
    };
    let Some(at) = at else { return system };
    let Ok(log) = laravel::resolve::<AuditLog>().await else {
        return system;
    };
    let until = at
        .checked_add(laravel::time::SignedDuration::from_secs(1))
        .unwrap_or(at);
    let mut newest = None;
    for code in ["shop.variant_updated", "shop.variant_created"] {
        let Ok(action) = code.parse::<AuditCode>() else {
            continue;
        };
        let filter = AuditList {
            action: Some(action),
            from: Some(at),
            to: Some(until),
            ..AuditList::default()
        };
        if let Ok(page) = log.list(filter).await {
            let found = page.items.into_iter().find(|entry| {
                entry
                    .target
                    .as_ref()
                    .is_some_and(|target| target.id == Some(variant))
            });
            if let Some(entry) = found {
                newest = Some(entry.actor);
                break;
            }
        }
    }
    newest.unwrap_or(system)
}

// --- the events ---

macro_rules! variant_event {
    ($name:ident, $text:literal) => {
        #[doc = concat!("The event of the action that emits `", $text, "`.")]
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
        pub struct $name {
            /// Who, through which source and when.
            pub meta: EventMeta,
            /// The variant's identifier.
            pub variant: String,
        }

        impl ContentEvent for $name {
            fn name(&self) -> &'static str {
                $text
            }

            fn meta(&self) -> &EventMeta {
                &self.meta
            }

            fn to_json(&self) -> Value {
                self.meta.json($text, json!({ "variant": self.variant }))
            }
        }
    };
}

variant_event!(VariantCreated, "VariantCreated");
variant_event!(VariantUpdated, "VariantUpdated");
variant_event!(VariantDeleted, "VariantDeleted");

/// The audit draft of a change to a variant.
fn audit(id: laravel::str::Uuid, sku: &str, details: Value) -> AuditDraft {
    AuditDraft {
        target: Some(AuditTargetDraft {
            kind: TargetKind::extension(VARIANT_KIND),
            id: Some(id),
            label: sku.to_owned(),
        }),
        site: None,
        site_group: None,
        details,
    }
}

const MANAGE_NEEDS: &[Permission] = &[Permission::Capability(Capability::Extension(MANAGE))];
const VIEW_NEEDS: &[Permission] = &[Permission::Capability(Capability::Extension(VIEW))];

// --- the actions ---

fn yes() -> bool {
    true
}

/// `CreateVariant` (`shop_variant_create`): adds a variant to a leaf.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateVariant {
    /// The leaf the variant belongs to.
    pub leaf: LeafId,
    /// 3 to 32 capitals, digits and hyphens, not used by another variant.
    pub sku: String,
    /// At most 80 characters.
    #[serde(default)]
    pub label: String,
    /// The price in minor units, 0 or more.
    pub price: i64,
    /// Whether it is for sale. Default true.
    #[serde(default = "yes")]
    pub active: bool,
}

impl Action for CreateVariant {
    type Output = Variant;
    const META: ActionMeta = ActionMeta {
        name: "CreateVariant",
        wire_name: "shop_variant_create",
        audit_code: "shop.variant_created",
        event: "VariantCreated",
        title: "Create a variant",
        description: "Adds a variant with a SKU, a label and a price in minor units to a leaf.",
        needs: MANAGE_NEEDS,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// The capability, and a leaf the principal may edit that is not in the trash.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        cx.access()
            .capability(cx.principal(), MANAGE.into(), None)
            .await?;
        editable_leaf(cx, self.leaf).await
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let mut problems = Vec::new();
        if !sku_form(&self.sku) {
            problems.push(problem("sku", SKU_INVALID));
        } else {
            let taken = laravel::db::table(TABLE)
                .filter(col("sku").eq(self.sku.as_str()))
                .count()
                .await
                .map_err(query_error)?;
            if taken > 0 {
                problems.push(problem("sku", SKU_TAKEN));
            }
        }
        problems.extend(value_problems(Some(&self.label), Some(self.price)));
        if problems.is_empty() {
            Ok(())
        } else {
            Err(validation_failed(problems))
        }
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<Variant>, Error> {
        let id = laravel::str::Uuid::new_v4();
        let now = cx.now();
        laravel::db::table(TABLE)
            .insert(laravel::db::values! {
                id: id,
                leaf_id: self.leaf.as_uuid(),
                sku: self.sku.as_str(),
                label: self.label.as_str(),
                price: self.price,
                active: self.active,
                version: 1_i64,
                created_at: now,
                updated_at: now,
            })
            .await
            .map_err(|error| {
                // A second create with the same SKU that passed `validate` at the same time.
                if laravel::db::is_unique_violation(&error) {
                    validation_failed(vec![problem("sku", SKU_TAKEN)])
                } else {
                    query_error(error)
                }
            })?;
        let variant = Variant::from(find(id, &id.to_string()).await?);
        let event = VariantCreated {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            variant: variant.id.clone(),
        };
        Ok(Outcome::changed(
            variant.clone(),
            audit(id, &variant.sku, json!({})),
            vec![Box::new(event)],
        ))
    }
}

/// `UpdateVariant` (`shop_variant_update`): changes a variant's label, price or status.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateVariant {
    /// The variant.
    pub variant: String,
    /// The version the change is based on: the variant's `version` when it was read.
    pub base_version: u64,
    /// At most 80 characters.
    #[serde(default)]
    pub label: Option<String>,
    /// The price in minor units, 0 or more.
    #[serde(default)]
    pub price: Option<i64>,
    /// Whether it is for sale.
    #[serde(default)]
    pub active: Option<bool>,
}

impl Action for UpdateVariant {
    type Output = Variant;
    const META: ActionMeta = ActionMeta {
        name: "UpdateVariant",
        wire_name: "shop_variant_update",
        audit_code: "shop.variant_updated",
        event: "VariantUpdated",
        title: "Update a variant",
        description: "Changes the label, the price or the status of a variant. The base version \
                      must be its current version.",
        needs: MANAGE_NEEDS,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        cx.access()
            .capability(cx.principal(), MANAGE.into(), None)
            .await
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let id = variant_id(&self.variant, "variant")?;
        let row = find(id, &self.variant).await?;
        if u64::try_from(row.version).ok() != Some(self.base_version) {
            return Err(stale(id, &row).await);
        }
        let problems = value_problems(self.label.as_deref(), self.price);
        if problems.is_empty() {
            Ok(())
        } else {
            Err(validation_failed(problems))
        }
    }

    /// Writes only when the row is still at the base version: a save that passed `validate` at
    /// the same time as another one answers `stale_version` instead of overwriting it.
    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<Variant>, Error> {
        let id = variant_id(&self.variant, "variant")?;
        let row = find(id, &self.variant).await?;
        let base = i64::try_from(self.base_version).unwrap_or(i64::MAX);
        if row.version != base {
            return Err(stale(id, &row).await);
        }
        let mut changed: Vec<&str> = Vec::new();
        let label = self.label.unwrap_or_else(|| row.label.clone());
        if label != row.label {
            changed.push("label");
        }
        let price = self.price.unwrap_or(row.price);
        if price != row.price {
            changed.push("price");
        }
        let active = self.active.unwrap_or(row.active);
        if active != row.active {
            changed.push("active");
        }
        if changed.is_empty() {
            return Ok(Outcome::unchanged(Variant::from(row)));
        }
        let now = cx.now();
        let written = laravel::db::table(TABLE)
            .filter(col("id").eq(id))
            .filter(col("version").eq(base))
            .update(laravel::db::values! {
                label: label.as_str(),
                price: price,
                active: active,
                version: base + 1,
                updated_at: now,
            })
            .await
            .map_err(query_error)?;
        if written == 0 {
            let current = find(id, &self.variant).await?;
            return Err(stale(id, &current).await);
        }
        let variant = Variant::from(find(id, &self.variant).await?);
        let event = VariantUpdated {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            variant: variant.id.clone(),
        };
        Ok(Outcome::changed(
            variant.clone(),
            audit(id, &variant.sku, json!({ "changed": changed })),
            vec![Box::new(event)],
        ))
    }
}

/// The output of `DeleteVariant`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VariantDeletedOutput {
    /// The deleted variant.
    pub variant: String,
}

/// `DeleteVariant` (`shop_variant_delete`): deletes a variant. Only a person may do it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteVariant {
    /// The variant.
    pub variant: String,
}

impl Action for DeleteVariant {
    type Output = VariantDeletedOutput;
    const META: ActionMeta = ActionMeta {
        name: "DeleteVariant",
        wire_name: "shop_variant_delete",
        audit_code: "shop.variant_deleted",
        event: "VariantDeleted",
        title: "Delete a variant",
        description: "Deletes a variant for good.",
        needs: MANAGE_NEEDS,
        user_only: true,
        cli: true,
        mcp: true,
        destructive: true,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        cx.access()
            .capability(cx.principal(), MANAGE.into(), None)
            .await
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let id = variant_id(&self.variant, "variant")?;
        find(id, &self.variant).await.map(|_| ())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<VariantDeletedOutput>, Error> {
        let id = variant_id(&self.variant, "variant")?;
        let row = find(id, &self.variant).await?;
        laravel::db::table(TABLE)
            .filter(col("id").eq(id))
            .delete()
            .await
            .map_err(query_error)?;
        let event = VariantDeleted {
            meta: EventMeta::new(Self::META.name, cx.principal(), cx.now()),
            variant: self.variant.clone(),
        };
        Ok(Outcome::changed(
            VariantDeletedOutput {
                variant: self.variant,
            },
            audit(id, &row.sku, json!({})),
            vec![Box::new(event)],
        ))
    }
}

// --- the reads ---

/// The order of `shop_variant_list`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
pub enum VariantSort {
    /// By SKU, A to Z.
    #[default]
    #[serde(rename = "sku")]
    Sku,
    /// By SKU, Z to A.
    #[serde(rename = "-sku")]
    SkuDescending,
    /// By price, lowest first.
    #[serde(rename = "price")]
    Price,
    /// By price, highest first.
    #[serde(rename = "-price")]
    PriceDescending,
}

fn first_page() -> u32 {
    1
}

fn twenty() -> u32 {
    20
}

/// `shop_variant_list`: a page of variants.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VariantList {
    /// Only the variants of this leaf.
    #[serde(default)]
    pub leaf: Option<LeafId>,
    /// Matches the SKU and the label, ignoring case.
    #[serde(default)]
    pub q: String,
    /// Only active or only inactive variants.
    #[serde(default)]
    pub active: Option<bool>,
    /// `sku`, `-sku`, `price` or `-price`; then by identifier.
    #[serde(default)]
    pub sort: VariantSort,
    /// From 1.
    #[serde(default = "first_page")]
    pub page: u32,
    /// 1 to 100. Default 20.
    #[serde(default = "twenty")]
    pub per_page: u32,
}

impl Read for VariantList {
    type Output = Page<Variant>;
    const META: ReadMeta = ReadMeta {
        name: "shop_variant_list",
        struct_name: "VariantList",
        title: "List variants",
        description: "Lists the variants, 20 per page, optionally of one leaf, matching a search \
                      or a status.",
        needs: VIEW_NEEDS,
        user_only: false,
        cli: true,
        mcp: true,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<Page<Variant>, Error> {
        cx.access()
            .capability(cx.principal(), VIEW.into(), None)
            .await?;
        let page = self.page.max(1);
        let per_page = self.per_page.clamp(1, 100);
        let q = self.q.trim().to_owned();
        let query = laravel::db::table(TABLE)
            .filter(self.leaf.map(|leaf| col("leaf_id").eq(leaf.as_uuid())))
            .filter(self.active.map(|active| col("active").eq(active)))
            .when(!q.is_empty(), |query| {
                query.filter(col("sku").contains(q.as_str()) | col("label").contains(q.as_str()))
            });
        let total = query.count().await.map_err(query_error)?;
        let ordered = match self.sort {
            VariantSort::Sku => query.order_by(col("sku").asc()),
            VariantSort::SkuDescending => query.order_by(col("sku").desc()),
            VariantSort::Price => query.order_by(col("price").asc()),
            VariantSort::PriceDescending => query.order_by(col("price").desc()),
        };
        let rows: Vec<VariantRow> = ordered
            .order_by(col("id").asc())
            .limit(u64::from(per_page))
            .offset(u64::from(page - 1) * u64::from(per_page))
            .get()
            .await
            .map_err(query_error)?;
        Ok(Page {
            items: rows.into_iter().map(Variant::from).collect(),
            total,
            page,
            per_page,
        })
    }
}

/// One variant with the title of its leaf.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VariantDetail {
    /// The variant.
    #[serde(flatten)]
    pub variant: Variant,
    /// The leaf's title on the first site of its group; empty when the principal may not view the
    /// leaf there.
    pub leaf_title: String,
}

/// `shop_variant_get`: one variant with the title of its leaf.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VariantGet {
    /// The variant.
    pub variant: String,
}

impl Read for VariantGet {
    type Output = VariantDetail;
    const META: ReadMeta = ReadMeta {
        name: "shop_variant_get",
        struct_name: "VariantGet",
        title: "Get a variant",
        description: "Returns one variant with the title of its leaf.",
        needs: VIEW_NEEDS,
        user_only: false,
        cli: true,
        mcp: true,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<VariantDetail, Error> {
        cx.access()
            .capability(cx.principal(), VIEW.into(), None)
            .await?;
        let id = variant_id(&self.variant, "variant")?;
        let variant = Variant::from(find(id, &self.variant).await?);
        let leaf = variant
            .leaf
            .parse::<laravel::str::Uuid>()
            .ok()
            .and_then(|uuid| LeafId::from_uuid(uuid).ok());
        let mut leaf_title = String::new();
        if let Some(leaf) = leaf {
            let localizations = cx
                .storage()
                .localizations(leaf)
                .await
                .map_err(storage_error)?;
            let first_site = localizations.first().and_then(|summary| {
                cx.sites()
                    .group(&summary.site_group)
                    .and_then(|group| group.sites().first())
                    .map(|site| site.handle().to_owned())
            });
            let summary = localizations
                .iter()
                .find(|summary| Some(&summary.site) == first_site.as_ref())
                .or_else(|| localizations.first());
            // `storage()` answers for every leaf; the title shows only where the principal may
            // view the leaf.
            if let Some(summary) = summary
                && cx
                    .access()
                    .leaf(cx.principal(), LeafAction::View, leaf, &summary.site)
                    .await
                    .is_ok()
            {
                leaf_title = summary.title.clone();
            }
        }
        Ok(VariantDetail {
            variant,
            leaf_title,
        })
    }
}
