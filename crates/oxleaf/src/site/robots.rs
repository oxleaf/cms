//! Crawler rules belong to a site. A host has one robots.txt, including all its site prefixes.
//! Compile the file at registration. Requests only read the document of a known site host.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use laravel::container::Registrar;
use laravel::http::{Method, Next, Request, Response, header, middleware};
use laravel::routing::Router;

use super::{Site, SiteGroupBuilder, SiteRegistry};
use crate::Oxleaf;

/// Opt-in training controls. Keep the search and user-request agents separate. Google-Extended
/// also controls some grounding outside Search. CCBot supplies the shared Common Crawl corpus.
const TRAINING: [&str; 4] = ["GPTBot", "Google-Extended", "CCBot", "ClaudeBot"];

/// Production robots.txt rules relative to a site. The site's prefix is added at boot.
///
/// ```ignore
/// group.site("nl", |site| {
///     site.locale("nl").prefix("/nl").robots(
///         RobotsRules::new()
///             .disallow("/*?p=*")
///             .disallow_for("ExampleBot", "/archive/")
///             .block_ai_training(),
///     )
/// });
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RobotsRules {
    rules: Vec<(String, String)>,
}

impl RobotsRules {
    /// Start with the site's sitemap and the system paths of a shared admin host.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Disallow a site-relative path pattern for every crawler.
    #[must_use]
    pub fn disallow(self, path: &str) -> Self {
        self.disallow_for("*", path)
    }

    /// Add a site-relative path pattern for one user agent. Its group also includes the
    /// rules for all crawlers, because crawlers normally pick only the most specific group.
    #[must_use]
    pub fn disallow_for(mut self, agent: &str, path: &str) -> Self {
        self.rules.push((agent.to_owned(), path.to_owned()));
        self
    }

    /// Ask GPTBot, Google-Extended, CCBot and ClaudeBot to skip this site. This leaves the
    /// dedicated search crawlers under the general rules. Crawlers decide whether to comply.
    #[must_use]
    pub fn block_ai_training(mut self) -> Self {
        for agent in TRAINING {
            self = self.disallow_for(agent, "/");
        }
        self
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        for (agent, path) in &self.rules {
            if agent != "*"
                && (agent.is_empty()
                    || !agent
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
            {
                return Err(format!("invalid robots.txt user agent {agent:?}"));
            }
            if !path.starts_with('/')
                || path
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '#' | '\\'))
            {
                return Err(format!(
                    "expected a robots.txt path starting with / and without spaces, controls, # or backslashes, got {path:?}"
                ));
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Document {
    groups: BTreeMap<String, BTreeSet<String>>,
    sitemaps: Vec<String>,
}

impl Document {
    fn add(&mut self, site: &Site, rules: &RobotsRules, admin: bool) {
        self.sitemaps.push(site.url("/sitemap.xml"));
        if admin {
            let all = self.groups.entry("*".to_owned()).or_default();
            all.insert("/admin".to_owned());
            all.insert("/mcp".to_owned());
        }
        for (agent, path) in &rules.rules {
            let name = self
                .groups
                .keys()
                .find(|name| name.eq_ignore_ascii_case(agent))
                .unwrap_or(agent)
                .clone();
            let paths = self.groups.entry(name).or_default();
            paths.insert(site.url_path(path));
            if path == "/" && !site.prefix().is_empty() {
                paths.insert(format!("{}$", site.prefix()));
            }
        }
    }

    fn render(mut self) -> String {
        let common = self.groups.remove("*").unwrap_or_default();
        let mut output = String::from("User-agent: *\n");
        if common.is_empty() {
            output.push_str("Allow: /\n");
        }
        for path in &common {
            let _ = writeln!(output, "Disallow: {path}");
        }
        for (agent, paths) in self.groups {
            let _ = writeln!(output, "\nUser-agent: {agent}");
            for path in common.union(&paths) {
                let _ = writeln!(output, "Disallow: {path}");
            }
        }
        output.push('\n');
        for sitemap in self.sitemaps {
            let _ = writeln!(output, "Sitemap: {sitemap}");
        }
        output
    }
}

struct RobotsFiles(BTreeMap<String, String>);

/// Outside production allow crawling so a crawler can see the noindex response header.
/// The root file then never advertises a sitemap, even for an app without a renderer.
pub(crate) fn register(app: &mut Registrar, sites: &SiteRegistry, registration: &Oxleaf) {
    let production = app.config().app.env.is_production();
    if !production {
        app.middleware().prepend(no_index);
    }
    let mut domains = BTreeSet::new();
    let mut files = BTreeMap::<String, Document>::new();
    let declarations = registration
        .site_groups()
        .iter()
        .flat_map(SiteGroupBuilder::sites);
    for (site, declared) in sites.sites().zip(declarations) {
        if let Some(domain) = super::route_domain(site.origin()) {
            domains.insert(domain);
        }
        let doc = files.entry(site.host_key().to_owned()).or_default();
        if production {
            doc.add(
                site,
                &declared.robots,
                site.host_key() == sites.admin_host_key(),
            );
        }
    }
    app.instance(RobotsFiles(
        files
            .into_iter()
            .map(|(host, doc)| {
                let text = if production {
                    doc.render()
                } else {
                    "User-agent: *\nDisallow:\n".to_owned()
                };
                (host, text)
            })
            .collect(),
    ));
    app.routing().routes(move |router: &mut Router| {
        for domain in &domains {
            router.domain(domain).group(|router| {
                router.get("/robots.txt", robots);
            });
        }
        router.get("/robots.txt", robots);
    });
}

async fn robots(request: Request) -> laravel::Result<Response> {
    let key = super::host::request_host(&request)
        .as_deref()
        .and_then(super::host::host_key)
        .ok_or_else(|| laravel::abort(404))?;
    let files = laravel::resolve::<RobotsFiles>().await?;
    let text = files.0.get(&key).ok_or_else(|| laravel::abort(404))?;
    let body = if request.method() == Method::HEAD {
        String::new()
    } else {
        text.clone()
    };
    Ok(Response::new(body).with_header(header::CONTENT_TYPE, "text/plain; charset=utf-8"))
}

#[middleware]
async fn no_index(request: Request, next: Next) -> Response {
    next.run(request)
        .await
        .with_header("x-robots-tag", "noindex, nofollow")
}
