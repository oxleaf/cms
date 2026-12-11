//! The admin: the embedded bundle, the routes that serve it and its data, and the descriptions of
//! admin screens that extensions register.
//!
//! - [`AdminBundle`]: the prebuilt React bundle of `admin-dist/`, embedded in the crate, served under
//!   [`STATIC_BASE`]. A site needs no Node and no admin code of its own to serve the admin.
//! - The routes under `/admin` on the admin origin: the files of the bundle, the shell document of
//!   every screen, and the admin's JSON transport for actions, reads, screens and the session
//!   operations. `OxleafServiceProvider` registers them.
//! - [`resource`]: a [`Resource`](resource::Resource) and a [`LeafSlot`](resource::LeafSlot), which
//!   an extension registers with `ExtensionBuilder::resource` and `ExtensionBuilder::leaf_slot`.
//! - [`Navigation`]: the site's order of the extension groups in the sidebar, and the groups it
//!   hides, set with `Oxleaf::navigation`.

#![allow(
    clippy::result_large_err,
    reason = "the routes answer oxleaf::Error, whose fields are part of the public API"
)]

mod bundle;
#[cfg(feature = "testing")]
pub(crate) mod contract;
pub(crate) mod describe;
mod faults;
pub(crate) mod http;
mod loaders;
mod navigation;
mod refs;
pub mod resource;
mod resource_loader;
mod resources;
pub(crate) mod screens;
mod shell;
mod statics;

pub use self::bundle::{AdminBundle, STATIC_BASE};
pub(crate) use self::describe::Descriptions;
pub use self::navigation::Navigation;

/// The message keys of problems that the specs of multisite, editorial access, delivery and assets
/// define, which the admin's bundles hold beside `oxleaf::schema::MESSAGE_KEYS`.
pub const SERVER_MESSAGE_KEYS: &[&str] = &[
    "account.currentPasswordWrong",
    "asset.filename.exists",
    "asset.filename.extension",
    "asset.filename.invalid",
    "asset.focalPoint.notImage",
    "asset.folder.exists",
    "asset.folder.invalidName",
    "asset.folder.notFound",
    "asset.folder.tooDeep",
    "asset.meta.controlCharacter",
    "asset.upload.contentMismatch",
    "asset.upload.empty",
    "asset.upload.missing",
    "asset.upload.sizeMismatch",
    "asset.upload.tooLarge",
    "asset.upload.tooManyPixels",
    "asset.upload.typeNotAllowed",
    "asset.upload.unreadableImage",
    "asset.upload.unsafeSvg",
    "auth.passwordTooLong",
    "auth.passwordTooShort",
    "redirect.duplicate",
    "redirect.fromFormat",
    "redirect.fromInvalid",
    "redirect.pathInUse",
    "redirect.self",
    "redirect.targetInvalid",
    "schedule.future",
    "schedule.order",
    "schedule.publishRequired",
    "schedule.required",
    "tokens.nameTaken",
    "tokens.scopeRequired",
    "users.choosePanel",
    "users.emailTaken",
    "users.rolesRequired",
    "validation.reference.otherGroup",
    "validation.slug.home",
    "validation.slug.invalid",
    "validation.slug.pathTooLong",
    "validation.slug.required",
    "validation.slug.reserved",
    "validation.slug.taken",
];

/// Registers the admin's routes and their state: the bundle, its facts and the admin version.
pub(crate) fn register(
    app: &mut laravel::container::Registrar,
    bundle: AdminBundle,
    schema_json: &str,
    admin_origin: &str,
    poll_interval_ms: u32,
    resources: Vec<(&'static str, Vec<&'static str>)>,
) {
    http::register(
        app,
        http::AdminState::new(
            bundle,
            schema_json,
            admin_origin,
            poll_interval_ms,
            resources,
        ),
    );
}
