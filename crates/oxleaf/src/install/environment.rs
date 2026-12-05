//! The environment variables Oxleaf reads (docs/spec/starter-hosting.md 8.1, 8.2).
//!
//! Every variable is in [`ENVIRONMENT`]. The provider reads them once, at boot, into
//! [`OxleafConfig`]: a set variable with a value outside what it accepts stops the boot with
//! `oxleaf: <NAME> <reason>` (boot check 1), an empty value counts as unset, and a variable of
//! scope [`EnvScope::Testing`] means nothing to a binary built without the cargo feature
//! `testing`. A variable whose name starts with `OXLEAF_` and that the catalogue does not know is
//! reported with one warning line and otherwise ignored ([`unknown_variables`]).
//!
//! The site variables and `OXLEAF_ADMIN_URL` are validated by docs/spec/multisite.md in boot
//! check 3, with its own messages; `OXLEAF_TOKEN` is read by the commands that use it, never at
//! boot.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

use laravel::config::Env;

/// Who sets a variable: the app in every environment, or the test kit and the fixture apps only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvScope {
    /// Read by every app.
    App,
    /// Read only by a binary built with the cargo feature `testing`, and ignored, without a
    /// warning, by every other binary (8.2 rule 4).
    Testing,
}

/// One variable of the catalogue (8.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnvVar {
    /// The name; `OXLEAF_SITE_<HANDLE>_URL` for the variable of each site.
    pub name: &'static str,
    /// The value an unset (or empty) variable stands for; `None` where the default is not a
    /// fixed text: required, "off", or the value of another variable.
    pub default: Option<&'static str>,
    pub scope: EnvScope,
    /// The spec that defines the variable's meaning and accepted values.
    pub owner: &'static str,
}

/// The per-site pattern; `<HANDLE>` is the site handle in upper case with `-` replaced by `_`.
pub(crate) const SITE_URL: &str = "OXLEAF_SITE_<HANDLE>_URL";
pub(crate) const ADMIN_URL: &str = "OXLEAF_ADMIN_URL";
pub(crate) const ASSETS_DISK: &str = "OXLEAF_ASSETS_DISK";
pub(crate) const ASSETS_LOCAL_ROOT: &str = "OXLEAF_ASSETS_LOCAL_ROOT";
pub(crate) const ADMIN_POLL_INTERVAL_MS: &str = "OXLEAF_ADMIN_POLL_INTERVAL_MS";
pub(crate) const MCP_TIMEOUT_MS: &str = "OXLEAF_MCP_TIMEOUT_MS";
pub(crate) const MCP_RATE_LIMIT: &str = "OXLEAF_MCP_RATE_LIMIT";
pub(crate) const MCP_ALLOWED_ORIGINS: &str = "OXLEAF_MCP_ALLOWED_ORIGINS";
pub(crate) const TOKEN: &str = "OXLEAF_TOKEN";
pub(crate) const TEST_MODE: &str = "OXLEAF_TEST_MODE";
pub(crate) const TEST_NOW: &str = "OXLEAF_TEST_NOW";
pub(crate) const FIXTURE: &str = "OXLEAF_FIXTURE";

/// Whether a variable name is Oxleaf's: `OXLEAF_` followed by more. Written without a literal
/// that starts with `OXLEAF_`, since every such literal under `src` is a catalogue name
/// (AC-HOSTING-01).
fn is_oxleaf_name(name: &str) -> bool {
    name.strip_prefix("OXLEAF")
        .and_then(|rest| rest.strip_prefix('_'))
        .is_some_and(|rest| !rest.is_empty())
}

/// The defaults of 8.1 that the parser uses.
const DEFAULT_ASSETS_LOCAL_ROOT: &str = "storage/app/oxleaf-assets";
const DEFAULT_POLL_INTERVAL_MS: u32 = 15_000;
const DEFAULT_MCP_TIMEOUT_MS: u64 = 30_000;
const DEFAULT_MCP_RATE_LIMIT: u32 = 600;
const POLL_INTERVAL_RANGE: std::ops::RangeInclusive<u32> = 250..=600_000;

/// Every variable Oxleaf reads, in the order of the table of docs/spec/starter-hosting.md 8.1.
/// `OXLEAF_TEST_DB` and `OXLEAF_TEST_PG_URL` belong to the test kit, never to an app, and are not
/// in it.
pub const ENVIRONMENT: &[EnvVar] = &[
    EnvVar {
        name: SITE_URL,
        default: None,
        scope: EnvScope::App,
        owner: "multisite.md",
    },
    EnvVar {
        name: ADMIN_URL,
        // The value of `APP_URL`.
        default: None,
        scope: EnvScope::App,
        owner: "multisite.md",
    },
    EnvVar {
        name: ASSETS_DISK,
        default: Some("local"),
        scope: EnvScope::App,
        owner: "starter-hosting.md",
    },
    EnvVar {
        name: ASSETS_LOCAL_ROOT,
        default: Some(DEFAULT_ASSETS_LOCAL_ROOT),
        scope: EnvScope::App,
        owner: "starter-hosting.md",
    },
    EnvVar {
        name: ADMIN_POLL_INTERVAL_MS,
        default: Some("15000"),
        scope: EnvScope::App,
        owner: "admin-architecture.md, editorial-access.md",
    },
    EnvVar {
        name: MCP_TIMEOUT_MS,
        default: Some("30000"),
        scope: EnvScope::App,
        owner: "actions.md",
    },
    EnvVar {
        name: MCP_RATE_LIMIT,
        default: Some("600"),
        scope: EnvScope::App,
        owner: "actions.md",
    },
    EnvVar {
        name: MCP_ALLOWED_ORIGINS,
        default: Some(""),
        scope: EnvScope::App,
        owner: "actions.md",
    },
    EnvVar {
        name: TOKEN,
        default: None,
        scope: EnvScope::App,
        owner: "actions.md",
    },
    EnvVar {
        name: TEST_MODE,
        // Off.
        default: None,
        scope: EnvScope::Testing,
        owner: "harness.md",
    },
    EnvVar {
        name: TEST_NOW,
        default: Some("2026-12-01T12:00:00Z"),
        scope: EnvScope::Testing,
        owner: "harness.md",
    },
    EnvVar {
        name: FIXTURE,
        default: None,
        scope: EnvScope::Testing,
        owner: "harness.md",
    },
];

/// The names among `vars` that start with `OXLEAF_` and are neither in [`ENVIRONMENT`] nor the
/// site variable of one of `site_handles` (8.2 rule 5), sorted and each once. The pattern
/// `OXLEAF_SITE_<HANDLE>_URL` itself is no variable anybody sets, so it counts as unknown.
pub fn unknown_variables(vars: impl Iterator<Item = String>, site_handles: &[&str]) -> Vec<String> {
    let sites: Vec<String> = site_handles
        .iter()
        .map(|handle| crate::site::url_variable(handle))
        .collect();
    let unknown: BTreeSet<String> = vars
        .filter(|name| is_oxleaf_name(name))
        .filter(|name| {
            !ENVIRONMENT
                .iter()
                .any(|variable| variable.name != SITE_URL && variable.name == name)
        })
        .filter(|name| !sites.contains(name))
        .collect();
    unknown.into_iter().collect()
}

/// Whether the provider registers the default local asset disk `oxleaf-assets` (8.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetsDisk {
    /// `local`, the default: a public local disk at [`OxleafConfig::assets_local_root`].
    Local,
    /// `external`: the host or the app supplies the disk.
    External,
}

/// The parsed environment of one app (8.2): read once, at boot; a change needs a restart.
/// `TestApp::config()` returns it, and the container holds it as a singleton.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct OxleafConfig {
    /// `OXLEAF_ADMIN_POLL_INTERVAL_MS`: the presence poll interval, 250 to 600000.
    pub poll_interval_ms: u32,
    /// `OXLEAF_MCP_TIMEOUT_MS`: the time one MCP call may take, at least 1.
    pub mcp_timeout_ms: u64,
    /// `OXLEAF_MCP_RATE_LIMIT`: MCP requests per token per 60 seconds; 0 is off.
    pub mcp_rate_limit: u32,
    /// `OXLEAF_MCP_ALLOWED_ORIGINS`: the further origins that may call `/mcp` from a browser, in
    /// their canonical form and the order given.
    pub mcp_allowed_origins: Vec<String>,
    /// The admin origin: `OXLEAF_ADMIN_URL`, else the origin of `APP_URL` (docs/spec/multisite.md
    /// 2.3), canonical. Empty when neither is valid; boot check 3 then stops the boot.
    pub admin_origin: String,
    /// `OXLEAF_ASSETS_DISK`.
    pub assets_disk: AssetsDisk,
    /// `OXLEAF_ASSETS_LOCAL_ROOT`, a relative value taken relative to the app's base path.
    pub assets_local_root: PathBuf,
    /// Test mode: the cargo feature `testing` and `OXLEAF_TEST_MODE=1` (docs/spec/harness.md 5.1).
    pub test_mode: bool,
}

/// One variable whose value is outside what it accepts: the boot error `oxleaf: <NAME> <reason>`
/// of 8.2 rule 2.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EnvError {
    pub(crate) name: &'static str,
    pub(crate) reason: String,
}

impl fmt::Display for EnvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "oxleaf: {} {}", self.name, self.reason)
    }
}

/// The boot error of check 1: every error of the group, one per line, each `oxleaf: <NAME>
/// <reason>`.
pub(crate) fn boot_message(errors: &[String]) -> String {
    errors.join("\n")
}

impl OxleafConfig {
    /// Reads the variables of 8.1 that the configuration holds. `base_path` is the app's;
    /// `admin_origin` comes from the site variables (multisite.md validates it in check 3);
    /// `test_mode` is what the provider decided from `OXLEAF_TEST_MODE`.
    pub(crate) fn read(
        env: &Env,
        base_path: &Path,
        admin_origin: Option<String>,
        test_mode: bool,
    ) -> Result<OxleafConfig, Vec<EnvError>> {
        let mut errors = Vec::new();
        let mut check = |name: &'static str, reason: Option<String>| {
            if let Some(reason) = reason {
                errors.push(EnvError { name, reason });
            }
        };

        let assets_disk = match value(env, ASSETS_DISK).as_deref() {
            None | Some("local") => AssetsDisk::Local,
            Some("external") => AssetsDisk::External,
            Some(_) => {
                check(ASSETS_DISK, Some("must be local or external".to_owned()));
                AssetsDisk::Local
            }
        };
        let assets_local_root = base_path.join(
            value(env, ASSETS_LOCAL_ROOT).unwrap_or_else(|| DEFAULT_ASSETS_LOCAL_ROOT.to_owned()),
        );
        let poll_interval_ms = parse_or(
            env,
            ADMIN_POLL_INTERVAL_MS,
            DEFAULT_POLL_INTERVAL_MS,
            |text| {
                text.parse::<u32>()
                    .ok()
                    .filter(|ms| POLL_INTERVAL_RANGE.contains(ms))
            },
            "must be an integer from 250 to 600000",
            &mut check,
        );
        let mcp_timeout_ms = parse_or(
            env,
            MCP_TIMEOUT_MS,
            DEFAULT_MCP_TIMEOUT_MS,
            |text| text.parse::<u64>().ok().filter(|ms| *ms > 0),
            "must be a positive integer",
            &mut check,
        );
        let mcp_rate_limit = parse_or(
            env,
            MCP_RATE_LIMIT,
            DEFAULT_MCP_RATE_LIMIT,
            |text| text.parse::<u32>().ok(),
            "must be an integer of 0 or more",
            &mut check,
        );
        let mut mcp_allowed_origins = Vec::new();
        if let Some(list) = value(env, MCP_ALLOWED_ORIGINS) {
            for item in list
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
            {
                match crate::site::parse_origin(item, crate::site::PathRule::Forbidden) {
                    Ok(Some(origin)) => mcp_allowed_origins.push(origin.origin),
                    Ok(None) => {}
                    Err(reason) => check(
                        MCP_ALLOWED_ORIGINS,
                        Some(format!(
                            "must be a comma-separated list of origins: \"{item}\" is not an origin: {reason}"
                        )),
                    ),
                }
            }
        }

        if errors.is_empty() {
            Ok(OxleafConfig {
                poll_interval_ms,
                mcp_timeout_ms,
                mcp_rate_limit,
                mcp_allowed_origins,
                admin_origin: admin_origin.unwrap_or_default(),
                assets_disk,
                assets_local_root,
                test_mode,
            })
        } else {
            Err(errors)
        }
    }
}

/// The value of a variable, trimmed; `None` when it is unset or empty (8.2 rule 3).
pub(crate) fn value(env: &Env, name: &str) -> Option<String> {
    env.get::<String>(name)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// The parsed value of a variable, or its default when it is unset; a value `parse` refuses is
/// reported through `check` with `reason`.
fn parse_or<T: Copy>(
    env: &Env,
    name: &'static str,
    default: T,
    parse: impl Fn(&str) -> Option<T>,
    reason: &str,
    check: &mut impl FnMut(&'static str, Option<String>),
) -> T {
    match value(env, name) {
        None => default,
        Some(text) => parse(&text).unwrap_or_else(|| {
            check(name, Some(reason.to_owned()));
            default
        }),
    }
}

/// The names of the variables of `env` that start with `OXLEAF_` and hold a value. The
/// framework's `Env` lists its names only in its `Debug` form (values are left out there because
/// they may be secrets), so the names are read from that form.
pub(crate) fn oxleaf_names(env: &Env) -> Vec<String> {
    let debug = format!("{env:?}");
    let mut names = BTreeSet::new();
    let mut rest = debug.as_str();
    while let Some(start) = rest.find("\"OXLEAF") {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else {
            break;
        };
        let name = &after[..end];
        if is_oxleaf_name(name)
            && name
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
            && value(env, name).is_some()
        {
            names.insert(name.to_owned());
        }
        rest = &after[end + 1..];
    }
    names.into_iter().collect()
}

/// The warning line of an unknown variable (8.2 rule 5).
pub(crate) fn unknown_warning(name: &str) -> String {
    format!("oxleaf: unknown environment variable {name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(vars: &[(&str, &str)]) -> Env {
        vars.iter().copied().collect()
    }

    fn read(vars: &[(&str, &str)]) -> Result<OxleafConfig, Vec<EnvError>> {
        OxleafConfig::read(
            &env(vars),
            Path::new("/app"),
            Some("http://localhost:8000".to_owned()),
            false,
        )
    }

    #[test]
    fn the_catalogue_is_the_table_of_section_8_1() {
        let names: Vec<&str> = ENVIRONMENT.iter().map(|variable| variable.name).collect();
        assert_eq!(
            names,
            [
                "OXLEAF_SITE_<HANDLE>_URL",
                "OXLEAF_ADMIN_URL",
                "OXLEAF_ASSETS_DISK",
                "OXLEAF_ASSETS_LOCAL_ROOT",
                "OXLEAF_ADMIN_POLL_INTERVAL_MS",
                "OXLEAF_MCP_TIMEOUT_MS",
                "OXLEAF_MCP_RATE_LIMIT",
                "OXLEAF_MCP_ALLOWED_ORIGINS",
                "OXLEAF_TOKEN",
                "OXLEAF_TEST_MODE",
                "OXLEAF_TEST_NOW",
                "OXLEAF_FIXTURE",
            ]
        );
        let testing: Vec<&str> = ENVIRONMENT
            .iter()
            .filter(|variable| variable.scope == EnvScope::Testing)
            .map(|variable| variable.name)
            .collect();
        assert_eq!(
            testing,
            ["OXLEAF_TEST_MODE", "OXLEAF_TEST_NOW", "OXLEAF_FIXTURE"]
        );
        assert_eq!(ENVIRONMENT[10].default, Some("2026-12-01T12:00:00Z"));
    }

    #[test]
    fn unset_and_empty_variables_take_their_defaults() {
        for vars in [
            &[][..],
            &[
                ("OXLEAF_ADMIN_POLL_INTERVAL_MS", ""),
                ("OXLEAF_MCP_TIMEOUT_MS", "  "),
                ("OXLEAF_ASSETS_DISK", ""),
            ][..],
        ] {
            let config = read(vars).expect("the defaults parse");
            assert_eq!(config.poll_interval_ms, 15_000);
            assert_eq!(config.mcp_timeout_ms, 30_000);
            assert_eq!(config.mcp_rate_limit, 600);
            assert!(config.mcp_allowed_origins.is_empty());
            assert_eq!(config.assets_disk, AssetsDisk::Local);
            assert_eq!(
                config.assets_local_root,
                Path::new("/app/storage/app/oxleaf-assets")
            );
            assert_eq!(config.admin_origin, "http://localhost:8000");
        }
    }

    #[test]
    fn values_inside_the_accepted_ranges_parse() {
        let config = read(&[
            ("OXLEAF_ADMIN_POLL_INTERVAL_MS", "250"),
            ("OXLEAF_MCP_TIMEOUT_MS", "1"),
            ("OXLEAF_MCP_RATE_LIMIT", "0"),
            (
                "OXLEAF_MCP_ALLOWED_ORIGINS",
                " https://Tools.Example.test/ , http://localhost:5173,",
            ),
            ("OXLEAF_ASSETS_DISK", "external"),
            ("OXLEAF_ASSETS_LOCAL_ROOT", "/srv/assets"),
        ])
        .expect("every value is accepted");

        assert_eq!(config.poll_interval_ms, 250);
        assert_eq!(config.mcp_timeout_ms, 1);
        assert_eq!(config.mcp_rate_limit, 0);
        assert_eq!(
            config.mcp_allowed_origins,
            ["https://tools.example.test", "http://localhost:5173"]
        );
        assert_eq!(config.assets_disk, AssetsDisk::External);
        assert_eq!(config.assets_local_root, Path::new("/srv/assets"));
        assert_eq!(
            read(&[("OXLEAF_ADMIN_POLL_INTERVAL_MS", "600000")])
                .expect("the upper bound")
                .poll_interval_ms,
            600_000
        );
    }

    #[test]
    fn values_outside_the_accepted_ranges_are_one_error_each_in_catalogue_order() {
        let errors = read(&[
            ("OXLEAF_MCP_RATE_LIMIT", "-1"),
            ("OXLEAF_ADMIN_POLL_INTERVAL_MS", "fast"),
            ("OXLEAF_MCP_TIMEOUT_MS", "0"),
            (
                "OXLEAF_MCP_ALLOWED_ORIGINS",
                "https://ok.test,ftp://no.test",
            ),
            ("OXLEAF_ASSETS_DISK", "s3"),
        ])
        .expect_err("five values are refused");
        let lines: Vec<String> = errors.iter().map(ToString::to_string).collect();

        assert_eq!(
            lines,
            [
                "oxleaf: OXLEAF_ASSETS_DISK must be local or external",
                "oxleaf: OXLEAF_ADMIN_POLL_INTERVAL_MS must be an integer from 250 to 600000",
                "oxleaf: OXLEAF_MCP_TIMEOUT_MS must be a positive integer",
                "oxleaf: OXLEAF_MCP_RATE_LIMIT must be an integer of 0 or more",
                "oxleaf: OXLEAF_MCP_ALLOWED_ORIGINS must be a comma-separated list of origins: \"ftp://no.test\" is not an origin: its scheme is not http or https",
            ]
        );
        for (value, refused) in [
            ("249", true),
            ("600001", true),
            ("100", true),
            ("1000", false),
        ] {
            assert_eq!(
                read(&[("OXLEAF_ADMIN_POLL_INTERVAL_MS", value)]).is_err(),
                refused,
                "{value}"
            );
        }
    }

    #[test]
    fn unknown_variables_are_the_oxleaf_names_outside_the_catalogue_and_the_sites() {
        // Only catalogue names here: every `OXLEAF_` literal under `src` is a catalogue name
        // (AC-HOSTING-01). The unknown names are tried in tests/ac/hosting.rs.
        let site = crate::site::url_variable("lab-en");
        let names = [ADMIN_URL, TOKEN, &site, SITE_URL, "APP_URL", ADMIN_URL];

        let unknown = unknown_variables(names.map(String::from).into_iter(), &["lab-en"]);

        assert_eq!(unknown, [SITE_URL]);
        assert!(
            unknown_variables(std::iter::once(site), &["lab-nl"]).len() == 1,
            "the variable of a site that is not registered is unknown"
        );
        assert_eq!(
            unknown_warning(TOKEN),
            "oxleaf: unknown environment variable OXLEAF_TOKEN"
        );
    }

    #[test]
    fn the_names_of_set_oxleaf_variables_come_from_the_environment() {
        let env = env(&[
            ("OXLEAF_TOKEN", "1"),
            ("OXLEAF_FIXTURE", ""),
            ("APP_URL", "http://localhost"),
            ("OXLEAF_MCP_RATE_LIMIT", "5"),
        ]);

        assert_eq!(oxleaf_names(&env), [MCP_RATE_LIMIT, TOKEN]);
    }
}
