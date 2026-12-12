//! The schema `Hosts` ("Test schemas") and its environment `E-HOSTS`.
//!
//! An AC that says "changed so that" or "except" builds the app with that one difference:
//! `Hosts::new().changed(|schema| schema.site("alpha-be").prefix = Some("/nl".into()))`,
//! `Hosts::new().except("OXLEAF_SITE_ALPHA_NL_URL", "http://staging.alpha.test:8080")`,
//! `Hosts::new().unset("OXLEAF_SITE_ALPHA_NL_URL")`. An AC whose boot is expected to fail
//! asserts on the `SiteConfigError` list of [`Hosts::boot_failure`].
//!
//! Every app of the schema has its app route `GET /probe`, which answers [`probe`].

use std::sync::Arc;

use oxleaf::prelude::*;
use oxleaf::site::{SiteConfigError, SiteRegistry};
use oxleaf::testing::{TestApp, TestAppBuilder};
use serde_json::{Value, json};

/// `doc`: routable, allowed child types `doc`, one field `title` (text, the title source).
#[derive(ContentType)]
#[content_type(children(Doc))]
pub struct Doc {
    pub title: String,
}

/// The environment `E-HOSTS`.
pub const E_HOSTS: [(&str, &str); 8] = [
    ("APP_ENV", "production"),
    ("APP_URL", "https://app.test"),
    ("OXLEAF_ADMIN_URL", "https://admin.test"),
    ("OXLEAF_SITE_ALPHA_EN_URL", "https://alpha.test"),
    ("OXLEAF_SITE_ALPHA_NL_URL", "https://alpha.test"),
    ("OXLEAF_SITE_ALPHA_BE_URL", "https://alpha.test"),
    ("OXLEAF_SITE_BETA_EN_URL", "https://beta.test:8443"),
    ("OXLEAF_TEST_MODE", "1"),
];

/// A site group of the schema, as `oxleaf.rs` declares it. `None` is a setter that is not
/// called.
#[derive(Clone, Debug)]
pub struct GroupDef {
    pub handle: String,
    pub name: Option<String>,
    pub sites: Vec<SiteDef>,
}

/// A site of the schema, as `oxleaf.rs` declares it. `None` is a setter that is not called.
#[derive(Clone, Debug)]
pub struct SiteDef {
    pub handle: String,
    pub name: Option<String>,
    pub locale: Option<String>,
    pub prefix: Option<String>,
    /// The site this site follows; `None` when it follows none.
    pub follows: Option<String>,
}

/// The registration of the schema: the content type `doc` and the site groups, in order.
#[derive(Clone, Debug)]
pub struct HostsSchema {
    pub groups: Vec<GroupDef>,
}

fn site(handle: &str, name: &str, locale: &str, prefix: &str) -> SiteDef {
    SiteDef {
        handle: handle.to_owned(),
        name: Some(name.to_owned()),
        locale: Some(locale.to_owned()),
        prefix: Some(prefix.to_owned()),
        follows: None,
    }
}

impl Default for HostsSchema {
    /// `alpha` with `alpha-en`, `alpha-nl` at `/nl` and `alpha-be` at
    /// `/nl/be`; `beta` with `beta-en` at `/shop`.
    fn default() -> Self {
        HostsSchema {
            groups: vec![
                GroupDef {
                    handle: "alpha".to_owned(),
                    name: Some("Alpha".to_owned()),
                    sites: vec![
                        site("alpha-en", "Alpha EN", "en", ""),
                        site("alpha-nl", "Alpha NL", "nl", "/nl"),
                        site("alpha-be", "Alpha BE", "nl-BE", "/nl/be"),
                    ],
                },
                GroupDef {
                    handle: "beta".to_owned(),
                    name: Some("Beta".to_owned()),
                    sites: vec![site("beta-en", "Beta EN", "en", "/shop")],
                },
            ],
        }
    }
}

impl HostsSchema {
    /// The group with this handle (the first, when two share it).
    ///
    /// # Panics
    ///
    /// Panics when the schema has no such group.
    pub fn group(&mut self, handle: &str) -> &mut GroupDef {
        self.groups
            .iter_mut()
            .find(|group| group.handle == handle)
            .unwrap_or_else(|| panic!("the schema has no group {handle:?}"))
    }

    /// The site with this handle (the first, when two share it).
    ///
    /// # Panics
    ///
    /// Panics when the schema has no such site.
    pub fn site(&mut self, handle: &str) -> &mut SiteDef {
        self.groups
            .iter_mut()
            .flat_map(|group| group.sites.iter_mut())
            .find(|site| site.handle == handle)
            .unwrap_or_else(|| panic!("the schema has no site {handle:?}"))
    }

    /// Registers the schema, as its `oxleaf.rs` would.
    pub fn configure(&self, ox: &mut Oxleaf) {
        ox.content_type::<Doc>();
        for group in &self.groups {
            ox.site_group(&group.handle, |builder| {
                if let Some(name) = &group.name {
                    builder.name(name);
                }
                for site in &group.sites {
                    builder.site(&site.handle, |mut builder| {
                        if let Some(name) = &site.name {
                            builder = builder.name(name);
                        }
                        if let Some(locale) = &site.locale {
                            builder = builder.locale(locale);
                        }
                        if let Some(prefix) = &site.prefix {
                            builder = builder.prefix(prefix);
                        }
                        if let Some(follows) = &site.follows {
                            builder = builder.follows(follows);
                        }
                        builder
                    });
                }
            });
        }
        super::admin_role(ox);
    }
}

/// What the app route `GET /probe` answers: `{ "site", "site_group", "locale", "path",
/// "admin_origin" }`, taken from `oxleaf::site::current()` and `oxleaf::site::host_match()` inside
/// the request; the first four are null when there is no `SiteContext`. It takes no request: an app
/// route reads the site through those two functions.
pub fn probe() -> Value {
    let site = oxleaf::site::current();
    let host_match = oxleaf::site::host_match();
    json!({
        "site": site.as_ref().map(|context| context.site.handle()),
        "site_group": site.as_ref().map(|context| context.site_group.handle()),
        "locale": site.as_ref().map(|context| context.locale.as_str()),
        "path": site.as_ref().map(|context| context.path.as_str()),
        "admin_origin": host_match.map(|host_match| host_match.admin_origin),
    })
}

/// An app of the schema `Hosts` with the environment `E-HOSTS`, before it is built.
#[derive(Clone, Debug)]
pub struct Hosts {
    schema: HostsSchema,
    environment: Vec<(String, String)>,
}

impl Default for Hosts {
    fn default() -> Self {
        Self::new()
    }
}

impl Hosts {
    /// The schema of the table with `E-HOSTS`.
    pub fn new() -> Hosts {
        Hosts {
            schema: HostsSchema::default(),
            environment: E_HOSTS
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        }
    }

    /// The schema changed so that …
    pub fn changed(mut self, change: impl FnOnce(&mut HostsSchema)) -> Hosts {
        change(&mut self.schema);
        self
    }

    /// `E-HOSTS` except `name=value`: a variable of `E-HOSTS` gets the value, another is added.
    pub fn except(mut self, name: &str, value: &str) -> Hosts {
        match self
            .environment
            .iter_mut()
            .find(|(existing, _)| existing == name)
        {
            Some((_, existing)) => value.clone_into(existing),
            None => self.environment.push((name.to_owned(), value.to_owned())),
        }
        self
    }

    /// `E-HOSTS` except that `name` is unset: the empty value, which counts as unset and keeps the
    /// kit from giving the variable a default.
    pub fn unset(self, name: &str) -> Hosts {
        self.except(name, "")
    }

    /// The builder of the app with its app route `GET /probe`, for tests that add more.
    pub fn builder(&self) -> TestAppBuilder {
        let schema = Arc::new(self.schema.clone());
        let mut builder = TestApp::builder()
            .configure(move |ox| schema.configure(ox))
            .json_route("GET", "/probe", probe);
        for (name, value) in &self.environment {
            builder = builder.env(name, value);
        }
        builder
    }

    /// Boots the app; panics with the boot error when it does not boot.
    pub async fn boot(&self) -> TestApp {
        match self.builder().try_build().await {
            Ok(app) => app,
            Err(failure) => panic!("the boot failed: {}", failure.message),
        }
    }

    /// Boots the app and returns its `SiteRegistry`.
    pub async fn registry(&self) -> Arc<SiteRegistry> {
        self.boot().await.resolve::<SiteRegistry>()
    }

    /// The `SiteConfigError` list of a boot that is expected to fail.
    ///
    /// # Panics
    ///
    /// Panics when the app boots.
    pub async fn boot_failure(&self) -> Vec<SiteConfigError> {
        match self.builder().try_build().await {
            Ok(_) => panic!("the app booted"),
            Err(failure) => {
                assert!(
                    !failure.site_errors.is_empty(),
                    "the boot failed without site errors: {}",
                    failure.message
                );
                failure.site_errors
            }
        }
    }
}
