//! Sites and site groups (docs/spec/multisite.md).
//!
//! Site groups and sites are defined in the app's `src/oxleaf.rs` with
//! [`Oxleaf::site_group`](crate::Oxleaf::site_group). The builders only collect what the
//! registration says: calling a setter twice keeps the last value, they never panic and never
//! read the environment. Every problem is found by the boot validation of multisite.md 2.4, which
//! builds the [`SiteRegistry`] from the registration and the environment when
//! `OxleafServiceProvider` boots.
//!
//! Every request then passes [`HostResolver`], which resolves its host and path to a
//! [`SiteContext`] or answers for an unknown host (multisite.md 3); [`current`] and
//! [`host_match`] read the result anywhere in the request.

mod error;
mod host;
mod origin;
pub(crate) mod panel_paths;
mod registry;
mod validate;

pub use self::error::{SiteConfigError, SiteConfigErrors};
pub use self::host::{
    AdminOrigin, HostMatch, HostResolution, HostResolver, SiteContext, current, host_match,
};
pub(crate) use self::origin::{PathRule, parse_origin};
pub use self::registry::{Site, SiteGroup, SiteRegistry};
pub(crate) use self::validate::is_type_handle;
pub(crate) use self::validate::url_variable;
pub(crate) use self::validate::{SiteEnvironment, build_registry, configured_admin_origin};

use crate::schema::{DeclaredSection, Label, Panel};

/// The definition of one site group, as `configure` gives it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SiteGroupBuilder {
    handle: String,
    name: Option<String>,
    sites: Vec<SiteBuilder>,
    /// The panel sections, in the order of the `panels` calls (docs/spec/content-model.md 8).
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

    /// Declares the panels under one sidebar heading, in sidebar order
    /// (docs/spec/content-model.md 8.1). Each call adds a section; the sections keep the order of
    /// the calls. The panels are validated at boot (8.4).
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
}

impl SiteBuilder {
    fn new(handle: &str) -> SiteBuilder {
        SiteBuilder {
            handle: handle.to_owned(),
            name: None,
            locale: None,
            prefix: None,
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
