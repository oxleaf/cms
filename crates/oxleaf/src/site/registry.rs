//! The registry of sites and site groups.

use std::sync::Arc;

/// A site group, as the registry holds it after boot. Cheap to clone.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SiteGroup {
    inner: Arc<GroupInner>,
}

#[derive(PartialEq, Eq, Debug)]
struct GroupInner {
    handle: String,
    name: String,
    sites: Vec<Site>,
}

impl SiteGroup {
    pub(crate) fn new(handle: String, name: String, sites: Vec<Site>) -> SiteGroup {
        SiteGroup {
            inner: Arc::new(GroupInner {
                handle,
                name,
                sites,
            }),
        }
    }

    /// The handle of the site group.
    #[must_use]
    pub fn handle(&self) -> &str {
        &self.inner.handle
    }

    /// The declared name, or the humanized handle.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.inner.name
    }

    /// The sites in group order: the order of their declaration.
    #[must_use]
    pub fn sites(&self) -> &[Site] {
        &self.inner.sites
    }
}

/// A site, as the registry holds it after boot. Cheap to clone.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Site {
    inner: Arc<SiteInner>,
}

#[derive(PartialEq, Eq, Debug)]
pub(crate) struct SiteInner {
    pub(crate) handle: String,
    pub(crate) name: String,
    pub(crate) locale: String,
    pub(crate) strings: Option<super::strings::SiteStrings>,
    pub(crate) site_group: String,
    pub(crate) origin: String,
    pub(crate) host_key: String,
    pub(crate) prefix: String,
    pub(crate) follows: Option<String>,
}

impl Site {
    pub(crate) fn new(inner: SiteInner) -> Site {
        Site {
            inner: Arc::new(inner),
        }
    }

    /// The handle of the site.
    #[must_use]
    pub fn handle(&self) -> &str {
        &self.inner.handle
    }

    /// The declared name, or the humanized handle.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.inner.name
    }

    /// The locale in its canonical form (`en-GB`, `zh-Hant-TW`).
    #[must_use]
    pub fn locale(&self) -> &str {
        &self.inner.locale
    }

    /// The resolved interface messages, if the app registered a source catalogue.
    #[must_use]
    pub fn strings(&self) -> Option<&super::strings::SiteStrings> {
        self.inner.strings.as_ref()
    }

    /// The handle of the site's group.
    #[must_use]
    pub fn site_group(&self) -> &str {
        &self.inner.site_group
    }

    /// The origin from the site's variable: `https://example.com` or `http://example.com:8080`.
    #[must_use]
    pub fn origin(&self) -> &str {
        &self.inner.origin
    }

    /// `example.com`, or `example.com:8443` for a port other than 80 and 443.
    #[must_use]
    pub fn host_key(&self) -> &str {
        &self.inner.host_key
    }

    /// `""` (the origin's root) or one or more segments such as `/nl`.
    #[must_use]
    pub fn prefix(&self) -> &str {
        &self.inner.prefix
    }

    /// The URL path of a path within the site: the prefix followed by the path. For the path `/` of
    /// a site with a prefix that is the prefix followed by `/` (`/nl/`). A path without its leading
    /// `/` gets one.
    #[must_use]
    pub fn url_path(&self, path: &str) -> String {
        if path.starts_with('/') {
            format!("{}{path}", self.inner.prefix)
        } else {
            format!("{}/{path}", self.inner.prefix)
        }
    }

    /// The origin followed by [`url_path`](Self::url_path).
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.inner.origin, self.url_path(path))
    }

    /// The handle of the site this site follows; `None` when it follows none.
    #[must_use]
    pub fn follows(&self) -> Option<&str> {
        self.inner.follows.as_deref()
    }
}

/// A query reads the site: `Leaf::<Article>::query().site(&site)`.
impl crate::query::SiteKey for Site {
    fn site_handle(&self) -> &str {
        self.handle()
    }
}

/// Every site group and site of the app, with the admin origin. Built once, when
/// `OxleafServiceProvider` boots, and immutable afterwards; a singleton of the app's container.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SiteRegistry {
    groups: Vec<SiteGroup>,
    admin_origin: String,
    admin_host_key: String,
    /// The host key of `APP_URL`, one of the known host keys. `None` when `APP_URL` does not parse
    /// as an origin while `OXLEAF_ADMIN_URL` gives the admin origin.
    app_host_key: Option<String>,
    /// The known host keys: every site's, the admin host key and the host key of `APP_URL`, sorted
    /// ascending by byte, each once.
    known_host_keys: Vec<String>,
}

impl SiteRegistry {
    pub(crate) fn new(
        groups: Vec<SiteGroup>,
        admin_origin: String,
        admin_host_key: String,
        app_host_key: Option<String>,
    ) -> SiteRegistry {
        let mut known_host_keys: Vec<String> = groups
            .iter()
            .flat_map(SiteGroup::sites)
            .map(|site| site.host_key().to_owned())
            .chain([admin_host_key.clone()])
            .chain(app_host_key.clone())
            .collect();
        known_host_keys.sort_unstable();
        known_host_keys.dedup();
        SiteRegistry {
            groups,
            admin_origin,
            admin_host_key,
            app_host_key,
            known_host_keys,
        }
    }

    /// The site groups in declaration order.
    #[must_use]
    pub fn groups(&self) -> &[SiteGroup] {
        &self.groups
    }

    /// Every site: the groups in declaration order, each group's sites in group order.
    pub fn sites(&self) -> impl Iterator<Item = &Site> {
        self.groups.iter().flat_map(SiteGroup::sites)
    }

    /// The site group with this handle; `None` when no group has it.
    #[must_use]
    pub fn group(&self, handle: &str) -> Option<&SiteGroup> {
        self.groups.iter().find(|group| group.handle() == handle)
    }

    /// The site with this handle, in any group; `None` when no site has it.
    #[must_use]
    pub fn site(&self, handle: &str) -> Option<&Site> {
        self.sites().find(|site| site.handle() == handle)
    }

    /// The group of the site with this handle.
    #[must_use]
    pub fn group_of(&self, site: &str) -> Option<&SiteGroup> {
        self.groups.iter().find(|group| {
            group
                .sites()
                .iter()
                .any(|candidate| candidate.handle() == site)
        })
    }

    /// The sites that follow the site with this handle, in group order; empty when none does.
    #[must_use]
    pub fn followers(&self, site: &str) -> Vec<&Site> {
        self.sites()
            .filter(|candidate| candidate.follows() == Some(site))
            .collect()
    }

    /// Whether a site of the group with this handle follows another site.
    #[must_use]
    pub(crate) fn group_has_follower(&self, group: &str) -> bool {
        self.group(group)
            .is_some_and(|group| group.sites().iter().any(|site| site.follows().is_some()))
    }

    /// The origin of `OXLEAF_ADMIN_URL`, or of `APP_URL` when that variable is unset.
    #[must_use]
    pub fn admin_origin(&self) -> &str {
        &self.admin_origin
    }

    /// The host key of the admin origin: `example.com`, or `example.com:8443` for a port other
    /// than 80 and 443.
    #[must_use]
    pub fn admin_host_key(&self) -> &str {
        &self.admin_host_key
    }

    /// The host key of `APP_URL`; `None` when `APP_URL` is no origin and the admin origin came
    /// from `OXLEAF_ADMIN_URL`.
    #[must_use]
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the known host keys are computed from it at boot")
    )]
    pub(crate) fn app_host_key(&self) -> Option<&str> {
        self.app_host_key.as_deref()
    }

    /// The known host keys, sorted ascending by byte: the host key of every site, the admin host
    /// key and the host key of `APP_URL`. A subdomain of a known host is not known unless it is
    /// listed itself.
    #[must_use]
    pub(crate) fn known_host_keys(&self) -> &[String] {
        &self.known_host_keys
    }

    /// Whether a request's host key is a known host key.
    pub(crate) fn is_known_host_key(&self, key: &str) -> bool {
        self.known_host_keys
            .binary_search_by(|known| known.as_str().cmp(key))
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(prefix: &str) -> Site {
        Site::new(SiteInner {
            handle: "alpha-nl".to_owned(),
            name: "Alpha NL".to_owned(),
            locale: "nl".to_owned(),
            strings: None,
            site_group: "alpha".to_owned(),
            origin: "https://alpha.test".to_owned(),
            host_key: "alpha.test".to_owned(),
            prefix: prefix.to_owned(),
            follows: None,
        })
    }

    #[test]
    fn url_path_and_url_follow_the_table_of_4_5() {
        let root = site("");
        assert_eq!(root.url_path("/"), "/");
        assert_eq!(root.url("/"), "https://alpha.test/");
        assert_eq!(root.url_path("/about/team"), "/about/team");
        assert_eq!(root.url("/about/team"), "https://alpha.test/about/team");

        let nl = site("/nl");
        assert_eq!(nl.url_path("/"), "/nl/");
        assert_eq!(nl.url("/"), "https://alpha.test/nl/");
        assert_eq!(nl.url_path("/over-ons"), "/nl/over-ons");
        assert_eq!(nl.url("/over-ons"), "https://alpha.test/nl/over-ons");
        assert_eq!(nl.url_path("over-ons"), "/nl/over-ons");
        assert_eq!(nl.url_path(""), "/nl/");
    }
}
