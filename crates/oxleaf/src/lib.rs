//! Oxleaf: a lightweight, agent-first CMS for Laravel Rust.
//!
//! A site is a Laravel Rust app that depends on this crate. It describes its content model,
//! sites, panels, roles and transforms in one function in `src/oxleaf.rs` and hands that function
//! to [`OxleafServiceProvider`]:
//!
//! ```ignore
//! // src/oxleaf.rs
//! use oxleaf::prelude::*;
//!
//! pub fn configure(ox: &mut Oxleaf) {
//!     ox.content_type::<Article>();
//!     ox.site_group("demo", |group| {
//!         group.site("demo-en", |site| site.locale("en"));
//!     });
//!     for role in Role::defaults() {
//!         ox.role(role);
//!     }
//! }
//! ```
//!
//! The modules arrive as the beta grows; each one documents what it offers.

#![warn(missing_docs)]

// The derives of `oxleaf-macros` name `::oxleaf::…`; this makes those paths work inside the crate
// too, where `oxleaf::Seo` is declared with them.
extern crate self as oxleaf;

// Storage runs on the framework's `laravel::db`, which exists only with a database feature.
#[cfg(not(any(feature = "postgres", feature = "sqlite")))]
compile_error!("oxleaf needs the feature postgres or sqlite");

pub mod action;
pub mod admin;
pub mod asset;
pub mod audit;
pub mod auth;
pub mod cli;
pub mod clock;
pub mod delivery;
pub mod editorial;
pub mod embed;
pub mod id;
pub mod install;
#[cfg(feature = "mcp")]
pub mod mcp;
pub mod migrate;
pub mod prelude;
pub mod query;
pub mod render;
pub mod schema;
pub mod search;
mod seo;
pub mod site;
pub mod storage;
#[cfg(feature = "testing")]
pub mod testing;
pub mod time;
pub mod typegen;

#[doc(hidden)]
#[path = "private.rs"]
pub mod __private;

use std::any::TypeId;

pub use action::{Error, ErrorKind, Extension};
pub use admin::Navigation;
pub use install::OxleafServiceProvider;
pub use query::Leaf;
// The macros of `oxleaf-macros`; sites never depend on that crate directly.
pub use oxleaf_macros::*;
pub use schema::Panel;
pub use seo::Seo;

use crate::auth::Role;
use crate::migrate::ContentMigration;
use crate::schema::{ContentType, SchemaBuilder};
use crate::site::SiteGroupBuilder;

/// What a site registers: the value `configure` in `src/oxleaf.rs` receives.
///
/// Everything registered on it is fixed at boot; nothing in the admin, the CLI or MCP changes it at
/// runtime.
#[derive(Debug)]
pub struct Oxleaf {
    /// The registered content types, in registration order, each once.
    pub(crate) content_types: Vec<RegisteredType>,
    /// The site groups in declaration order.
    pub(crate) site_groups: Vec<SiteGroupBuilder>,
    /// The site's source catalogue and optional translations.
    pub(crate) strings: Option<crate::site::strings::StringFiles>,
    /// The roles in registration order. They are not part of the schema description.
    pub(crate) roles: Vec<Role>,
    /// The content migrations in registration order, each Rust type once.
    pub(crate) migrations: Vec<crate::migrate::Registered>,
    /// The image transforms in registration order.
    pub(crate) transforms: Vec<crate::asset::Transform>,
    /// The asset settings of `assets`.
    pub(crate) assets: crate::asset::AssetConfig,
    /// The extensions in registration order, each Rust type once.
    pub(crate) extensions: Vec<crate::action::RegisteredExtension>,
    /// The order of the extension groups in the admin's sidebar and the hidden ones.
    pub(crate) navigation: crate::admin::Navigation,
    /// The renderer and the delivery options registered on it.
    pub(crate) delivery: crate::delivery::Delivery,
    /// The canonical JSON of `load_description`, which replaces the registered types.
    #[cfg(feature = "testing")]
    pub(crate) description: Option<String>,
    /// The further actions `action` registered, in registration order.
    #[cfg(feature = "testing")]
    pub(crate) actions: Vec<fn() -> Result<crate::action::ActionEntry, String>>,
    /// The seeds `oxleaf::testing::seed::register` registered, in registration order.
    #[cfg(feature = "testing")]
    pub(crate) seeds: Vec<crate::testing::seed::RegisteredSeed>,
}

/// A registered content type: what `describe` it has.
#[derive(Debug)]
pub(crate) struct RegisteredType {
    type_id: TypeId,
    pub(crate) describe: fn(&mut SchemaBuilder),
}

impl Oxleaf {
    pub(crate) fn new() -> Self {
        Self {
            content_types: Vec::new(),
            site_groups: Vec::new(),
            strings: None,
            roles: Vec::new(),
            migrations: Vec::new(),
            transforms: Vec::new(),
            assets: crate::asset::AssetConfig::default(),
            extensions: Vec::new(),
            navigation: crate::admin::Navigation::default(),
            delivery: crate::delivery::Delivery::default(),
            #[cfg(feature = "testing")]
            description: None,
            #[cfg(feature = "testing")]
            actions: Vec::new(),
            #[cfg(feature = "testing")]
            seeds: Vec::new(),
        }
    }

    /// Registers a content type and everything it reaches: the blocks of its block sets, their
    /// nested block sets and its field groups, recursively. Registering the same Rust type twice
    /// is a no-op.
    pub fn content_type<T: ContentType>(&mut self) -> &mut Self {
        let type_id = TypeId::of::<T>();
        if !self
            .content_types
            .iter()
            .any(|registered| registered.type_id == type_id)
        {
            self.content_types.push(RegisteredType {
                type_id,
                describe: T::describe,
            });
        }
        self
    }

    /// Defines one site group. Groups keep their declaration order.
    pub fn site_group(
        &mut self,
        handle: &str,
        define: impl FnOnce(&mut SiteGroupBuilder),
    ) -> &mut Self {
        let mut group = SiteGroupBuilder::new(handle);
        define(&mut group);
        self.site_groups.push(group);
        self
    }

    /// Registers a role, once per role. Roles keep their registration order; boot check 4 validates
    /// them.
    pub fn role(&mut self, role: Role) -> &mut Self {
        self.roles.push(role);
        self
    }

    /// Registers a content migration. Registration order does not matter: pending migrations run
    /// in ascending order of their IDs. Registering the same Rust type twice is a no-op. Boot
    /// check 2 rejects an ID that is not of the form `YYYY_MM_DD_HHMMSS_name` and an ID that two
    /// migrations share.
    pub fn migration<M: ContentMigration>(&mut self) -> &mut Self {
        let registration = crate::migrate::Registered::of::<M>();
        if !self
            .migrations
            .iter()
            .any(|registered| registered.same_type(&registration))
        {
            self.migrations.push(registration);
        }
        self
    }

    /// Registers an extension: the actions, reads, capabilities, audit codes, target kinds, message
    /// keys, admin resources, leaf slots and tables its `register` adds, all under its namespace.
    /// Extensions keep their registration order; registering the same Rust type twice is a no-op.
    /// The boot checks the namespace and every key.
    pub fn extension<E: crate::action::Extension>(&mut self) -> &mut Self {
        let registration = crate::action::RegisteredExtension::of::<E>();
        if !self
            .extensions
            .iter()
            .any(|registered| registered.same_type(&registration))
        {
            self.extensions.push(registration);
        }
        self
    }

    /// Orders or hides the extension groups of the admin's sidebar. A namespace that no registered
    /// extension has stops the boot with `unknown namespace in navigation: <name>`. Several calls
    /// change the same value.
    pub fn navigation(&mut self, f: impl FnOnce(&mut crate::admin::Navigation)) -> &mut Self {
        f(&mut self.navigation);
        self
    }

    /// Registers the one renderer of all the app's sites, and returns the delivery options to
    /// register on it: layout leaves, props extensions, the not-found page, the transform of the
    /// sharing image and the sitemap page size. Without a renderer the app serves no site pages. A
    /// second call stops the boot with "oxleaf: a renderer is already registered".
    pub fn renderer(
        &mut self,
        renderer: impl crate::delivery::Renderer,
    ) -> &mut crate::delivery::Delivery {
        self.delivery.set_renderer(std::sync::Arc::new(renderer));
        &mut self.delivery
    }

    /// The site groups in declaration order, as registered.
    #[must_use]
    pub fn site_groups(&self) -> &[SiteGroupBuilder] {
        &self.site_groups
    }

    /// Replaces the registered content types, blocks and field groups with those of the given
    /// canonical JSON. Panels, sites, roles and transforms stay as registered. JSON that does not
    /// read as a description stops the boot with `SchemaError::InvalidJson`.
    #[cfg(feature = "testing")]
    pub fn load_description(&mut self, json: &str) -> &mut Self {
        self.description = Some(json.to_owned());
        self
    }

    /// Registers a further action beside Oxleaf's own: the test actions of the test schemas. The
    /// beta has no public way for an app to add actions, so the method exists only with the cargo
    /// feature `testing`. The boot fails when its struct name or wire name is taken (`duplicate
    /// action wire name: <wire_name>`).
    #[cfg(feature = "testing")]
    pub fn action<A: crate::action::Action>(&mut self) -> &mut Self {
        self.actions.push(crate::action::ActionEntry::of::<A>);
        self
    }
}
