//! Sites and site groups.
//!
//! Site groups and sites are defined in the app's `src/oxleaf.rs` with
//! [`Oxleaf::site_group`](crate::Oxleaf::site_group). The builders only collect what the
//! registration says: calling a setter twice keeps the last value, they never panic and never read
//! the environment. Every problem is found by the boot validation, which builds the
//! [`SiteRegistry`] from the registration and the environment when `OxleafServiceProvider` boots.
//!
//! Every request then passes [`HostResolver`], which resolves its host and path to a
//! [`SiteContext`] or answers for an unknown host; [`current`] and [`host_match`] read the result
//! anywhere in the request.
//!
//! [`tree`] holds the rules of a site group's tree: its roots, slugs, paths and where a new leaf
//! goes. [`localizations`] reads a leaf's state on every site of its group,
//! [`enabled_sites_of_subtree`] and [`document_sites_of_subtree`] the sites of a subtree, and
//! `EnableLeaf` and `DisableLeaf` switch a leaf on and off per site (with [`StartFrom`] for a first
//! localization); [`check_reference_groups`] finds the references of a document into another site group, and
//! [`shared`] keeps the values of shared fields equal on every site of the group;
//! [`translate`] merges one site's document of a leaf into another's for `TranslateLeaf`;
//! [`follow`] carries a save into the working drafts of the sites that follow the saved site.

mod enable;
mod error;
pub mod follow;
mod host;
mod localization;
mod origin;
pub(crate) mod panel_paths;
mod references;
mod registry;
mod robots;
pub mod shared;
pub mod strings;
pub mod translate;
pub mod tree;
mod validate;

pub(crate) use self::enable::{
    Enabling, StartOptions, check_disable, plan_enable, reference_site, write_disable, write_enable,
};
pub use self::enable::{StartFrom, document_sites_of_subtree, enabled_sites_of_subtree};
pub use self::error::{SiteConfigError, SiteConfigErrors};
pub(crate) use self::host::admin_routes;
pub(crate) use self::host::reserve_oxleaf_paths;
pub use self::host::{
    AdminOrigin, HostMatch, HostResolution, HostResolver, SiteContext, current, host_match,
};
pub(crate) use self::localization::derive as derive_localizations;
pub use self::localization::{LocalizationInfo, LocalizationState, localizations};
pub(crate) use self::origin::{PathRule, parse_origin, route_domain};
pub(crate) use self::references::other_group_problems;
pub use self::references::{LeafOnSite, check_reference_groups, resolve_leaf};
pub use self::registry::{Site, SiteGroup, SiteRegistry};
pub use self::robots::RobotsRules;
pub(crate) use self::robots::register as register_robots;
pub(crate) use self::validate::url_variable;
pub(crate) use self::validate::{SiteEnvironment, build_registry, configured_admin_origin};
pub(crate) use self::validate::{canonical_locale, is_type_handle};

use crate::schema::{DeclaredSection, Label, Panel};

/// The definition of one site group, as `configure` gives it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SiteGroupBuilder {
    handle: String,
    name: Option<String>,
    sites: Vec<SiteBuilder>,
    /// The panel sections, in the order of the `panels` calls.
    panels: Vec<DeclaredSection>,
}

impl SiteGroupBuilder {
    pub(crate) fn new(handle: &str) -> SiteGroupBuilder {
        SiteGroupBuilder {
            handle: handle.to_owned(),
            name: None,
            sites: Vec::new(),
            panels: Vec::new(),
        }
    }

    /// Display name. Default: the humanized handle ("brand-b" becomes "Brand b").
    pub fn name(&mut self, name: &str) -> &mut Self {
        self.name = Some(name.to_owned());
        self
    }

    /// Defines one site of this group. Sites keep their declaration order: the group order.
    pub fn site(
        &mut self,
        handle: &str,
        define: impl FnOnce(SiteBuilder) -> SiteBuilder,
    ) -> &mut Self {
        self.sites.push(define(SiteBuilder::new(handle)));
        self
    }

    /// Declares the panels under one sidebar heading, in sidebar order. Each call adds a section;
    /// the sections keep the order of the calls. The panels are validated at boot.
    pub fn panels(
        &mut self,
        heading: impl Into<Label>,
        panels: impl IntoIterator<Item = Panel>,
    ) -> &mut Self {
        self.panels.push(DeclaredSection::new(
            heading.into(),
            panels.into_iter().collect(),
        ));
        self
    }

    /// The handle as written.
    #[must_use]
    pub fn handle(&self) -> &str {
        &self.handle
    }

    /// The name as written; `None` when `name` was not called.
    #[must_use]
    pub fn declared_name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The sites in declaration order.
    #[must_use]
    pub fn sites(&self) -> &[SiteBuilder] {
        &self.sites
    }

    /// The panel sections in the order of the `panels` calls.
    pub(crate) fn panel_sections(&self) -> &[DeclaredSection] {
        &self.panels
    }
}

/// The definition of one site, as `configure` gives it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SiteBuilder {
    handle: String,
    name: Option<String>,
    locale: Option<String>,
    prefix: Option<String>,
    follows: Option<String>,
    robots: RobotsRules,
}

impl SiteBuilder {
    fn new(handle: &str) -> SiteBuilder {
        SiteBuilder {
            handle: handle.to_owned(),
            name: None,
            locale: None,
            prefix: None,
            follows: None,
            robots: RobotsRules::default(),
        }
    }

    /// Display name. Default: the humanized handle.
    #[must_use]
    pub fn name(mut self, name: &str) -> Self {
        self.name = Some(name.to_owned());
        self
    }

    /// The locale, a BCP 47 language tag. Required.
    #[must_use]
    pub fn locale(mut self, tag: &str) -> Self {
        self.locale = Some(tag.to_owned());
        self
    }

    /// The path prefix under the site's origin. Default `""` (the origin's root).
    #[must_use]
    pub fn prefix(mut self, prefix: &str) -> Self {
        self.prefix = Some(prefix.to_owned());
        self
    }

    /// This site follows another site of its group: a save of that site's working draft carries
    /// into this site's working draft. Default: it follows none.
    #[must_use]
    pub fn follows(mut self, site: &str) -> Self {
        self.follows = Some(site.to_owned());
        self
    }

    /// Add crawler rules to the production robots.txt served at the root of this site's host.
    #[must_use]
    pub fn robots(mut self, rules: RobotsRules) -> Self {
        self.robots = rules;
        self
    }

    /// The handle as written.
    #[must_use]
    pub fn handle(&self) -> &str {
        &self.handle
    }

    /// The name as written; `None` when `name` was not called.
    #[must_use]
    pub fn declared_name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The locale as written; `None` when `locale` was not called.
    #[must_use]
    pub fn declared_locale(&self) -> Option<&str> {
        self.locale.as_deref()
    }

    /// The prefix as written; `None` when `prefix` was not called.
    #[must_use]
    pub fn declared_prefix(&self) -> Option<&str> {
        self.prefix.as_deref()
    }

    /// The followed site's handle as written; `None` when `follows` was not called.
    #[must_use]
    pub fn declared_follows(&self) -> Option<&str> {
        self.follows.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builders_collect_and_the_last_value_wins() {
        let mut group = SiteGroupBuilder::new("demo");
        group
            .name("First")
            .name("Oxleaf Demo")
            .site("demo-en", |site| site.name("English").locale("en"))
            .site("demo-nl", |site| {
                site.locale("en").locale("nl").prefix("/x").prefix("/nl")
            });

        assert_eq!(group.handle(), "demo");
        assert_eq!(group.declared_name(), Some("Oxleaf Demo"));
        let handles: Vec<&str> = group.sites().iter().map(SiteBuilder::handle).collect();
        assert_eq!(handles, ["demo-en", "demo-nl"]);
        assert_eq!(group.sites()[0].declared_name(), Some("English"));
        assert_eq!(group.sites()[0].declared_prefix(), None);
        assert_eq!(group.sites()[1].declared_locale(), Some("nl"));
        assert_eq!(group.sites()[1].declared_prefix(), Some("/nl"));
    }

    #[test]
    fn the_builders_accept_anything_without_panicking() {
        let mut group = SiteGroupBuilder::new("Not A Handle");
        group
            .name("")
            .site("", |site| site.locale("??").prefix("//"));

        assert_eq!(group.sites()[0].declared_locale(), Some("??"));
    }
}
