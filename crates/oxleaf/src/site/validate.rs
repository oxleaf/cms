//! Building [`SiteRegistry`] at boot: the canonical forms of the handles, hosts and prefixes, the
//! origins and the validation of the site configuration.

use std::collections::{BTreeMap, HashMap, HashSet};

use laravel::config::Env;

use super::error::{SiteConfigError, SiteConfigErrors, code};
use super::origin::{Origin, PathRule, parse_origin};
use super::registry::{Site, SiteGroup, SiteInner, SiteRegistry};
use crate::Oxleaf;
use crate::schema::{SchemaDescription, humanize};

/// The pattern of a site variable; `<HANDLE>` is the site handle in upper case with `-` replaced by
/// `_`.
const SITE_VARIABLE: &str = "OXLEAF_SITE_<HANDLE>_URL";
const ADMIN_VARIABLE: &str = "OXLEAF_ADMIN_URL";
const APP_VARIABLE: &str = "APP_URL";

/// The first path segments reserved on every host.
const RESERVED_ON_EVERY_HOST: [&str; 6] = ["__oxleaf", "_data", "up", "storage", "vendor", "build"];
/// The first path segments reserved on the admin host key as well.
const RESERVED_ON_THE_ADMIN_HOST: [&str; 2] = ["admin", "mcp"];

/// The environment variable that holds the origin of the site with this handle:
/// `demo-en` gives `OXLEAF_SITE_DEMO_EN_URL`.
pub(crate) fn url_variable(site: &str) -> String {
    SITE_VARIABLE.replace("<HANDLE>", &site.to_ascii_uppercase().replace('-', "_"))
}

/// Whether `handle` is a type handle: `^[a-z][a-z0-9]*(-[a-z0-9]+)*$`, at most 64 characters.
pub(crate) fn is_type_handle(handle: &str) -> bool {
    handle.len() <= 64
        && handle.starts_with(|first: char| first.is_ascii_lowercase())
        && is_kebab_segment(handle)
}

/// `^[a-z0-9]+(-[a-z0-9]+)*$`: a prefix segment, and a type handle after its first letter.
fn is_kebab_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// The canonical form of a locale, or `None` when it does not match
/// `^[A-Za-z]{2,3}(-[A-Za-z]{4})?(-([A-Za-z]{2}|[0-9]{3}))?$`: the language in lower case, the
/// script in title case, the region in upper case.
pub(crate) fn canonical_locale(tag: &str) -> Option<String> {
    let mut parts = tag.split('-');
    let language = parts.next()?;
    if !(2..=3).contains(&language.len()) || !language.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let mut canonical = language.to_ascii_lowercase();
    let mut next = parts.next();
    if let Some(script) = next.filter(|part| part.len() == 4) {
        if !script.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            return None;
        }
        canonical.push('-');
        canonical.push_str(&script[..1].to_ascii_uppercase());
        canonical.push_str(&script[1..].to_ascii_lowercase());
        next = parts.next();
    }
    if let Some(region) = next {
        let letters = region.len() == 2 && region.bytes().all(|byte| byte.is_ascii_alphabetic());
        let digits = region.len() == 3 && region.bytes().all(|byte| byte.is_ascii_digit());
        if !letters && !digits {
            return None;
        }
        canonical.push('-');
        canonical.push_str(&region.to_ascii_uppercase());
    }
    match parts.next() {
        Some(_) => None,
        None => Some(canonical),
    }
}

/// The canonical form of a prefix, or `None` when it is not `""`, `"/"` or one or more segments
/// `/seg` without a trailing slash: `""` for `""` and `"/"`, else as written.
pub(crate) fn canonical_prefix(prefix: &str) -> Option<String> {
    if prefix.is_empty() || prefix == "/" {
        return Some(String::new());
    }
    let segments = prefix.strip_prefix('/')?;
    segments
        .split('/')
        .all(is_kebab_segment)
        .then(|| prefix.to_owned())
}

/// Whether a URL path's first segment is reserved on a host: `admin` and `mcp` only when the host
/// key is the admin host key.
pub(crate) fn is_reserved_segment(segment: &str, admin_host: bool) -> bool {
    RESERVED_ON_EVERY_HOST.contains(&segment)
        || (admin_host && RESERVED_ON_THE_ADMIN_HOST.contains(&segment))
}

/// The site variables, `OXLEAF_ADMIN_URL` and `APP_URL`, read once at boot and validated by boot
/// check 3. An empty value counts as unset.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(crate) struct SiteEnvironment {
    /// The value of each site variable that is set, by variable name.
    sites: HashMap<String, String>,
    admin_url: Option<String>,
    app_url: Option<String>,
}

impl SiteEnvironment {
    /// Reads the variable of every site whose handle is valid (the environment is read only for
    /// those), and the two admin origin variables.
    pub(crate) fn read(registration: &Oxleaf, env: &Env) -> SiteEnvironment {
        let sites = registration
            .site_groups()
            .iter()
            .flat_map(|group| group.sites())
            .filter(|site| is_type_handle(site.handle()))
            .filter_map(|site| {
                let variable = url_variable(site.handle());
                let value = env.get::<String>(&variable)?;
                Some((variable, value))
            })
            .collect();
        SiteEnvironment {
            sites,
            admin_url: env.get(ADMIN_VARIABLE),
            app_url: env.get(APP_VARIABLE),
        }
    }

    /// The admin origin these variables give: `OXLEAF_ADMIN_URL`, else the origin of `APP_URL`.
    /// `None` when it is not valid; boot check 3 reports why.
    fn admin_origin(&self) -> Option<String> {
        admin_origin(self, &app_origin(self))
            .ok()
            .map(|origin| origin.origin)
    }
}

/// The admin origin the environment gives, canonical: what `OxleafConfig::admin_origin` holds.
/// `None` when it is not valid; boot check 3 reports why.
pub(crate) fn configured_admin_origin(env: &Env) -> Option<String> {
    SiteEnvironment {
        sites: HashMap::new(),
        admin_url: env.get(ADMIN_VARIABLE),
        app_url: env.get(APP_VARIABLE),
    }
    .admin_origin()
}

/// What the validation knows about one declared site.
struct Declared<'a> {
    group: &'a str,
    handle: &'a str,
    name: Option<&'a str>,
    follows: Option<&'a str>,
    handle_valid: bool,
    locale: Option<String>,
    prefix: Option<String>,
    origin: Option<Origin>,
}

/// Builds the registry from the registration, the environment and the schema description, or
/// returns every error in the order of the checks. Without a description (the content model is
/// invalid, boot check 2 stops first) `tree.mixed_routability` is not evaluated.
pub(crate) fn build_registry(
    registration: &Oxleaf,
    environment: &SiteEnvironment,
    description: Option<&SchemaDescription>,
) -> Result<SiteRegistry, SiteConfigErrors> {
    let mut errors = Vec::new();

    // Definition errors, in declaration order: each group, then its sites.
    let mut declared = Vec::new();
    if registration.site_groups().is_empty() {
        errors.push(SiteConfigError::general(
            code::NO_GROUPS,
            "no site group is defined; define one with `ox.site_group(...)` in src/oxleaf.rs"
                .to_owned(),
        ));
    }
    let mut group_handles = HashSet::new();
    let mut site_handles = HashSet::new();
    // Every declared site by handle (the first declaration wins): its group and whom it follows.
    let mut every_site: HashMap<&str, (&str, Option<&str>)> = HashMap::new();
    for group in registration.site_groups() {
        for site in group.sites() {
            every_site
                .entry(site.handle())
                .or_insert((group.handle(), site.declared_follows()));
        }
    }
    for group in registration.site_groups() {
        let handle = group.handle();
        if !is_type_handle(handle) {
            errors.push(SiteConfigError::group(
                code::HANDLE_INVALID,
                handle,
                format!("the site group handle {handle:?} is not a type handle: {TYPE_HANDLE}"),
            ));
        } else if !group_handles.insert(handle) {
            errors.push(SiteConfigError::group(
                code::GROUP_DUPLICATE,
                handle,
                format!("two site groups have the handle {handle:?}"),
            ));
        }
        if group.sites().is_empty() {
            errors.push(SiteConfigError::group(
                code::GROUP_EMPTY,
                handle,
                format!("the site group {handle:?} defines no site"),
            ));
        }
        for site in group.sites() {
            let site_handle = site.handle();
            let handle_valid = is_type_handle(site_handle);
            if !handle_valid {
                errors.push(SiteConfigError::site(
                    code::HANDLE_INVALID,
                    site_handle,
                    format!("the site handle {site_handle:?} is not a type handle: {TYPE_HANDLE}"),
                ));
            } else if !site_handles.insert(site_handle) {
                errors.push(SiteConfigError::site(
                    code::DUPLICATE,
                    site_handle,
                    format!(
                        "two sites have the handle {site_handle:?}; site handles are unique \
                         across the install"
                    ),
                ));
            }
            let locale = match site.declared_locale() {
                None => {
                    errors.push(SiteConfigError::site(
                        code::LOCALE_MISSING,
                        site_handle,
                        format!(
                            "the site {site_handle:?} has no locale; set one with \
                             `site.locale(\"en\")`"
                        ),
                    ));
                    None
                }
                Some(tag) => {
                    let canonical = canonical_locale(tag);
                    if canonical.is_none() {
                        errors.push(SiteConfigError::site(
                            code::LOCALE_INVALID,
                            site_handle,
                            format!(
                                "the locale {tag:?} of the site {site_handle:?} is not a \
                                 language tag such as \"en\", \"nl-BE\" or \"zh-Hant-TW\""
                            ),
                        ));
                    }
                    canonical
                }
            };
            let declared_prefix = site.declared_prefix().unwrap_or("");
            let prefix = canonical_prefix(declared_prefix);
            if prefix.is_none() {
                errors.push(SiteConfigError::site(
                    code::PREFIX_INVALID,
                    site_handle,
                    format!(
                        "the prefix {declared_prefix:?} of the site {site_handle:?} is not \"\" \
                         or one or more segments such as \"/nl\" or \"/nl/be\" (lowercase \
                         letters, digits and hyphens, no trailing slash)"
                    ),
                ));
            }
            if let Err(message) = site.robots.validate() {
                errors.push(SiteConfigError::site(
                    code::ROBOTS_INVALID,
                    site_handle,
                    format!("site {site_handle:?}: {message}"),
                ));
            }
            if let Some(followed) = site.declared_follows() {
                errors.extend(follows_error(site_handle, handle, followed, &every_site));
            }
            declared.push(Declared {
                group: handle,
                handle: site_handle,
                name: site.declared_name(),
                follows: site.declared_follows(),
                handle_valid,
                locale,
                prefix,
                origin: None,
            });
        }
    }

    // The admin origin is needed for the reserved prefixes; its error comes after the sites'.
    let app = app_origin(environment);
    let admin = admin_origin(environment, &app);
    let admin_host_key = admin.as_ref().ok().map(|origin| origin.host_key.as_str());

    // Environment errors, in declaration order of the sites.
    let mut addresses: HashMap<(String, String), &str> = HashMap::new();
    for site in &mut declared {
        if !site.handle_valid {
            continue;
        }
        let variable = url_variable(site.handle);
        let parsed = environment
            .sites
            .get(&variable)
            .map(|value| parse_origin(value, PathRule::Forbidden));
        match parsed {
            None | Some(Ok(None)) => errors.push(SiteConfigError::variable(
                code::URL_MISSING,
                Some(site.handle),
                &variable,
                format!(
                    "the site {:?} has no origin: {variable} is not set",
                    site.handle
                ),
            )),
            Some(Err(reason)) => errors.push(SiteConfigError::variable(
                code::URL_INVALID,
                Some(site.handle),
                &variable,
                format!(
                    "{variable}, the origin of the site {:?}, is not an origin: {reason}",
                    site.handle
                ),
            )),
            Some(Ok(Some(origin))) => site.origin = Some(origin),
        }
        let (Some(origin), Some(prefix)) = (&site.origin, &site.prefix) else {
            continue;
        };
        let admin_host = admin_host_key == Some(origin.host_key.as_str());
        if let Some(segment) = prefix
            .strip_prefix('/')
            .and_then(|rest| rest.split('/').next())
            && is_reserved_segment(segment, admin_host)
        {
            errors.push(SiteConfigError::site(
                code::PREFIX_RESERVED,
                site.handle,
                format!(
                    "the prefix {prefix:?} of the site {:?} starts with {segment:?}, a reserved \
                     path segment on its host {:?}",
                    site.handle, origin.host_key
                ),
            ));
        }
        let address = (origin.host_key.clone(), prefix.clone());
        if let Some(first) = addresses.get(&address) {
            errors.push(SiteConfigError::site(
                code::ADDRESS_DUPLICATE,
                site.handle,
                format!(
                    "the sites {first:?} and {:?} have the same address: host {:?} with the \
                     prefix {prefix:?}",
                    site.handle, origin.host_key
                ),
            ));
        } else {
            addresses.insert(address, site.handle);
        }
    }

    if let Err(error) = &admin {
        errors.push(error.clone());
    }

    if let Some(description) = description {
        errors.extend(mixed_routability(description));
    }

    if !errors.is_empty() {
        return Err(SiteConfigErrors(errors));
    }
    let Ok(admin) = admin else {
        unreachable!("an invalid admin origin is an error");
    };
    let strings = match &registration.strings {
        None => BTreeMap::new(),
        Some(files) => files
            .compile(
                declared
                    .iter()
                    .filter_map(|site| Some((site.handle, site.group, site.locale.as_deref()?))),
            )
            .map_err(|message| {
                SiteConfigErrors(vec![SiteConfigError::general(
                    code::STRINGS_INVALID,
                    message,
                )])
            })?,
    };
    Ok(SiteRegistry::new(
        groups(registration, declared, strings),
        admin.origin,
        admin.host_key,
        app.ok().flatten().map(|origin| origin.host_key),
    ))
}

const TYPE_HANDLE: &str = "lowercase kebab-case such as \"demo-en\", at most 64 characters";

/// The error of a site of `group` that follows `followed`, if any: an unknown handle, itself, a
/// site of another group, or a site that follows a site itself (following has one level).
fn follows_error(
    site: &str,
    group: &str,
    followed: &str,
    every_site: &HashMap<&str, (&str, Option<&str>)>,
) -> Option<SiteConfigError> {
    if followed == site {
        return Some(SiteConfigError::site(
            code::FOLLOWS_SELF,
            site,
            format!("the site {site:?} follows itself"),
        ));
    }
    let Some((other_group, followed_follows)) = every_site.get(followed) else {
        return Some(SiteConfigError::site(
            code::FOLLOWS_UNKNOWN,
            site,
            format!("the site {site:?} follows {followed:?}, which is no site"),
        ));
    };
    if *other_group != group {
        return Some(SiteConfigError::site(
            code::FOLLOWS_OTHER_GROUP,
            site,
            format!(
                "the site {site:?} of the group {group:?} follows {followed:?} of the group \
                 {other_group:?}; a site follows a site of its own group"
            ),
        ));
    }
    if followed_follows.is_some() {
        return Some(SiteConfigError::site(
            code::FOLLOWS_CHAIN,
            site,
            format!(
                "the site {site:?} follows {followed:?}, which follows a site itself; following \
                 has one level"
            ),
        ));
    }
    None
}

/// The origin of `APP_URL`, whose path is ignored. Unset (or empty) it is the framework's
/// default `APP_URL`, the URL the framework then serves the app at.
fn app_origin(environment: &SiteEnvironment) -> Result<Option<Origin>, super::origin::OriginError> {
    let set = environment
        .app_url
        .as_deref()
        .map(|value| parse_origin(value, PathRule::Ignored))
        .transpose()?
        .flatten();
    match set {
        Some(origin) => Ok(Some(origin)),
        None => parse_origin(&laravel::config::app::App::default().url, PathRule::Ignored),
    }
}

/// The admin origin: `OXLEAF_ADMIN_URL`, or the origin of `APP_URL` when that variable is unset or
/// empty.
fn admin_origin(
    environment: &SiteEnvironment,
    app: &Result<Option<Origin>, super::origin::OriginError>,
) -> Result<Origin, SiteConfigError> {
    let invalid = |variable: &str, reason: &dyn std::fmt::Display| {
        SiteConfigError::variable(
            code::ADMIN_URL_INVALID,
            None,
            variable,
            format!("{variable}, the admin origin, is not an origin: {reason}"),
        )
    };
    if let Some(value) = &environment.admin_url {
        match parse_origin(value, PathRule::Forbidden) {
            Ok(Some(origin)) => return Ok(origin),
            Ok(None) => {}
            Err(reason) => return Err(invalid(ADMIN_VARIABLE, &reason)),
        }
    }
    match app {
        Ok(Some(origin)) => Ok(origin.clone()),
        Ok(None) => Err(invalid(APP_VARIABLE, &"it is not set")),
        Err(reason) => Err(invalid(APP_VARIABLE, reason)),
    }
}

/// `tree.mixed_routability`: one error per content type and allowed child type of the other
/// routability, in description order.
fn mixed_routability(description: &SchemaDescription) -> Vec<SiteConfigError> {
    let kind = |routable: bool| if routable { "routable" } else { "non-routable" };
    description
        .content_types()
        .iter()
        .flat_map(|parent| {
            parent.children.iter().filter_map(move |child| {
                let child = description.content_type(child)?;
                (child.routable != parent.routable).then(|| {
                    SiteConfigError::general(
                        code::MIXED_ROUTABILITY,
                        format!(
                            "the content type {:?} ({}) allows the child type {:?} ({}); \
                             routable and non-routable types never mix",
                            parent.handle,
                            kind(parent.routable),
                            child.handle,
                            kind(child.routable)
                        ),
                    )
                })
            })
        })
        .collect()
}

/// The registry's groups, from a declaration that passed the validation.
fn groups(
    registration: &Oxleaf,
    declared: Vec<Declared<'_>>,
    mut strings: BTreeMap<String, super::strings::SiteStrings>,
) -> Vec<SiteGroup> {
    let mut declared = declared.into_iter();
    registration
        .site_groups()
        .iter()
        .map(|group| {
            let sites = declared
                .by_ref()
                .take(group.sites().len())
                .map(|site| {
                    let (Some(locale), Some(prefix), Some(origin)) =
                        (site.locale, site.prefix, site.origin)
                    else {
                        unreachable!("a site without errors has a locale, a prefix and an origin");
                    };
                    Site::new(SiteInner {
                        handle: site.handle.to_owned(),
                        name: name_or_humanized(site.name, site.handle),
                        locale,
                        strings: strings.remove(site.handle),
                        site_group: site.group.to_owned(),
                        origin: origin.origin,
                        host_key: origin.host_key,
                        prefix,
                        follows: site.follows.map(str::to_owned),
                    })
                })
                .collect();
            SiteGroup::new(
                group.handle().to_owned(),
                name_or_humanized(group.declared_name(), group.handle()),
                sites,
            )
        })
        .collect()
}

/// A declared name; an empty or missing one is the humanized handle.
fn name_or_humanized(name: Option<&str>, handle: &str) -> String {
    match name {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => humanize(handle),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_variable_is_named_after_the_handle() {
        assert_eq!(url_variable("demo-en"), "OXLEAF_SITE_DEMO_EN_URL");
        assert_eq!(url_variable("alpha-nl"), "OXLEAF_SITE_ALPHA_NL_URL");
        assert_eq!(url_variable("lab"), "OXLEAF_SITE_LAB_URL");
    }

    #[test]
    fn a_type_handle_is_lowercase_kebab_case_of_at_most_64_characters() {
        for handle in ["a", "demo", "demo-en", "brand-b", "a1-b2", &"a".repeat(64)] {
            assert!(is_type_handle(handle), "{handle:?}");
        }
        for handle in [
            "",
            "Beta_EN",
            "1beta",
            "beta--en",
            "beta-",
            "-beta",
            "beta_en",
            "béta",
            &"a".repeat(65),
        ] {
            assert!(!is_type_handle(handle), "{handle:?}");
        }
    }

    #[test]
    fn a_locale_is_canonical() {
        let cases = [
            ("en", "en"),
            ("NL", "nl"),
            ("nl-be", "nl-BE"),
            ("EN-gb", "en-GB"),
            ("ZH-hant-tw", "zh-Hant-TW"),
            ("sr-LATN", "sr-Latn"),
            ("es-419", "es-419"),
            ("fil", "fil"),
        ];
        for (tag, canonical) in cases {
            assert_eq!(canonical_locale(tag).as_deref(), Some(canonical), "{tag:?}");
        }
        for tag in [
            "",
            "english",
            "en_GB",
            "e",
            "en-",
            "-en",
            "en-G",
            "en-GBR",
            "en-12",
            "en-Latn-",
            "en-GB-x",
            "en-Latn-GB-1",
            "e1",
        ] {
            assert_eq!(canonical_locale(tag), None, "{tag:?}");
        }
    }

    #[test]
    fn a_prefix_is_canonical() {
        for (prefix, canonical) in [
            ("", ""),
            ("/", ""),
            ("/nl", "/nl"),
            ("/nl/be", "/nl/be"),
            ("/a-1/b2", "/a-1/b2"),
        ] {
            assert_eq!(
                canonical_prefix(prefix).as_deref(),
                Some(canonical),
                "{prefix:?}"
            );
        }
        for prefix in [
            "shop", "/shop/", "/Shop", "/sh op", "//shop", "/shop_1", "/-shop", "/shop-", "/a--b",
        ] {
            assert_eq!(canonical_prefix(prefix), None, "{prefix:?}");
        }
    }

    #[test]
    fn admin_and_mcp_are_reserved_only_on_the_admin_host() {
        for segment in ["__oxleaf", "_data", "up", "storage", "vendor", "build"] {
            assert!(is_reserved_segment(segment, false), "{segment}");
            assert!(is_reserved_segment(segment, true), "{segment}");
        }
        for segment in ["admin", "mcp"] {
            assert!(!is_reserved_segment(segment, false), "{segment}");
            assert!(is_reserved_segment(segment, true), "{segment}");
        }
        assert!(!is_reserved_segment("shop", true));
    }

    fn registration(define: impl FnOnce(&mut Oxleaf)) -> Oxleaf {
        let mut oxleaf = Oxleaf::new();
        define(&mut oxleaf);
        oxleaf
    }

    fn environment(variables: &[(&str, &str)]) -> SiteEnvironment {
        let env: Env = variables.iter().copied().collect();
        SiteEnvironment::read(
            &registration(|ox| {
                ox.site_group("lab", |group| {
                    group.site("lab-en", |site| site.locale("en"));
                });
            }),
            &env,
        )
    }

    #[test]
    fn the_environment_is_read_for_valid_handles_and_empty_is_unset() {
        let ox = registration(|ox| {
            ox.site_group("lab", |group| {
                group
                    .site("lab-en", |site| site.locale("en"))
                    .site("lab-nl", |site| site.locale("nl"))
                    .site("Lab_DE", |site| site.locale("de"));
            });
        });
        let env: Env = [
            ("OXLEAF_SITE_LAB_EN_URL", "http://lab.test"),
            ("OXLEAF_SITE_LAB_NL_URL", ""),
            ("OXLEAF_SITE_LAB_DE_URL", "http://de.lab.test"),
            ("OXLEAF_ADMIN_URL", ""),
            ("APP_URL", "https://app.test/"),
        ]
        .into_iter()
        .collect();

        let read = SiteEnvironment::read(&ox, &env);

        assert_eq!(
            read.sites,
            HashMap::from([(
                "OXLEAF_SITE_LAB_EN_URL".to_owned(),
                "http://lab.test".to_owned()
            )])
        );
        assert_eq!(read.admin_url, None);
        assert_eq!(read.app_url.as_deref(), Some("https://app.test/"));
    }

    #[test]
    fn the_admin_origin_falls_back_to_app_url_and_then_to_the_framework_default() {
        let admin = |variables: &[(&str, &str)]| {
            let environment = environment(variables);
            admin_origin(&environment, &app_origin(&environment)).map(|origin| origin.origin)
        };

        assert_eq!(
            admin(&[
                ("OXLEAF_ADMIN_URL", "https://admin.test"),
                ("APP_URL", "https://app.test")
            ]),
            Ok("https://admin.test".to_owned())
        );
        assert_eq!(
            admin(&[
                ("OXLEAF_ADMIN_URL", "  "),
                ("APP_URL", "https://app.test/base")
            ]),
            Ok("https://app.test".to_owned())
        );
        assert_eq!(admin(&[]), Ok("http://localhost".to_owned()));
        let error = admin(&[("APP_URL", "app.test")]).expect_err("APP_URL is no origin");
        assert_eq!(error.code, "site.admin_url_invalid");
        assert_eq!(error.variable.as_deref(), Some("APP_URL"));
    }

    #[test]
    fn a_valid_declaration_builds_the_registry_with_humanized_names() {
        // Without a description `tree.mixed_routability` is not evaluated; the integration tests
        // of the crate build one.
        let ox = registration(|ox| {
            ox.site_group("lab", |group| {
                group.site("lab-en", |site| site.locale("en"));
            });
        });
        let env: Env = [("OXLEAF_SITE_LAB_EN_URL", "http://lab.test")]
            .into_iter()
            .collect();
        let registry =
            build_registry(&ox, &SiteEnvironment::read(&ox, &env), None).expect("a registry");

        assert_eq!(registry.admin_origin(), "http://localhost");
        assert_eq!(registry.app_host_key(), Some("localhost"));
        assert_eq!(registry.site("lab-en").map(Site::name), Some("Lab en"));
        assert_eq!(registry.group("lab").map(SiteGroup::name), Some("Lab"));
    }
}
