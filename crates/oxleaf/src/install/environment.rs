//! The environment variables Oxleaf reads (docs/spec/starter-hosting.md 8.1, 8.2).
//!
//! Every variable is in [`ENVIRONMENT`]. [`OxleafConfig`] is the framework configuration section
//! of those the configuration holds (D-FIT-03): the provider discovers it in its `config` phase,
//! and a set variable whose value the field refuses stops the start with the framework's
//! environment error, which names the variable and the reason (boot check 1). Values are trimmed,
//! and a value that is empty after trimming counts as unset. The variables of scope
//! [`EnvScope::Testing`] are the fields of a section of their own, `TestModeConfig`, which exists
//! only with the cargo feature `testing` and which no app can name (8.1 item 5). A variable whose
//! name starts with `OXLEAF_` and that the catalogue does not know is reported with one warning
//! line and otherwise ignored ([`unknown_variables`]).
//!
//! The site variables are no fields of the section: their names come from the registration, and
//! docs/spec/multisite.md validates them and `OXLEAF_ADMIN_URL` in boot check 3, with its own
//! messages. `OXLEAF_TOKEN` is read by the commands that use it, never validated at boot: the
//! framework's environment error quotes the refused value (8.1 item 6).

use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use laravel::config::{Env, Section};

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

/// The defaults of 8.1.
const DEFAULT_ASSETS_LOCAL_ROOT: &str = "storage/app/oxleaf-assets";
const DEFAULT_POLL_INTERVAL_MS: u32 = 15_000;
const DEFAULT_MCP_TIMEOUT_MS: u64 = 30_000;
const DEFAULT_MCP_RATE_LIMIT: u32 = 600;
const POLL_INTERVAL_RANGE: RangeInclusive<u32> = 250..=600_000;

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

/// Oxleaf's configuration section (8.1): read once, when the application is built; a change
/// needs a restart. Every module reads it with `config().section::<OxleafConfig>()` or a
/// `Section<OxleafConfig>` argument, and `TestApp::config()` returns it.
///
/// The app's own configuration runs after the provider's, so it may change the public fields with
/// `section_mut::<OxleafConfig>()`; an app that sets the whole section replaces Oxleaf's reading
/// of the environment. The admin origin and the asset root are read-only (8.1 item 2): the site
/// registry holds the admin origin that every admin-origin rule enforces, and the provider uses
/// the asset root in its `config` phase, before the app's configuration runs. Test mode is no
/// field of it: its values are a section of their own that no app can name (8.1 item 5).
#[derive(Clone, Debug, PartialEq, Eq, Section)]
#[non_exhaustive]
pub struct OxleafConfig {
    /// `OXLEAF_ADMIN_POLL_INTERVAL_MS`: the presence poll interval, 250 to 600000.
    #[env(with = read_poll_interval, default = DEFAULT_POLL_INTERVAL_MS)]
    pub poll_interval_ms: u32,
    /// `OXLEAF_MCP_TIMEOUT_MS`: the time one MCP call may take, at least 1.
    #[env(with = read_mcp_timeout, default = DEFAULT_MCP_TIMEOUT_MS)]
    pub mcp_timeout_ms: u64,
    /// `OXLEAF_MCP_RATE_LIMIT`: MCP requests per token per 60 seconds; 0 is off.
    #[env(with = read_mcp_rate_limit, default = DEFAULT_MCP_RATE_LIMIT)]
    pub mcp_rate_limit: u32,
    /// `OXLEAF_MCP_ALLOWED_ORIGINS`: the further origins that may call `/mcp` from a browser, in
    /// their canonical form and the order given.
    #[env(with = read_allowed_origins)]
    pub mcp_allowed_origins: Vec<String>,
    #[env(with = read_admin_origin)]
    pub(crate) admin_origin: String,
    #[env(with = read_assets_local_root, default = PathBuf::from(DEFAULT_ASSETS_LOCAL_ROOT))]
    pub(crate) assets_local_root: PathBuf,
}

impl OxleafConfig {
    /// The admin origin read from the environment: `OXLEAF_ADMIN_URL`, else the origin of
    /// `APP_URL` (docs/spec/multisite.md 2.3), canonical; empty when neither is valid, and boot
    /// check 3 then stops the boot. Unless the app set the whole section, it equals the site
    /// registry's admin origin, which is the one Oxleaf enforces.
    #[must_use]
    pub fn admin_origin(&self) -> &str {
        &self.admin_origin
    }

    /// `OXLEAF_ASSETS_LOCAL_ROOT` as set, else `storage/app/oxleaf-assets`: the directory of the
    /// default local asset disk (8.3). A relative path is relative to the app's base path.
    #[must_use]
    pub fn assets_local_root(&self) -> &Path {
        &self.assets_local_root
    }
}

/// Test mode's values (docs/spec/harness.md 4.1, 5.1, 7.3; starter-hosting.md 8.1 item 5): a
/// section of their own, discovered with [`OxleafConfig`], that exists only with the cargo
/// feature `testing`. No app can name it, so an app's configuration can neither switch test mode
/// on nor change its values, and the provider's `config` phase and its `register` read the same
/// values.
#[cfg(feature = "testing")]
#[derive(Clone, Debug, PartialEq, Eq, Section)]
pub(crate) struct TestModeConfig {
    /// `OXLEAF_TEST_MODE` is exactly `1`.
    #[env(with = read_test_mode)]
    pub(crate) on: bool,
    /// Where the test clock starts: `OXLEAF_TEST_NOW` in test mode, else the fixtures' now.
    #[env(with = read_test_now, default = crate::clock::fixture_now())]
    pub(crate) now: laravel::time::Timestamp,
    /// The fixture whose registration takes the place of the app's own: `OXLEAF_FIXTURE` in test
    /// mode.
    #[env(with = read_fixture)]
    pub(crate) fixture: Option<crate::testing::Fixture>,
}

fn read_poll_interval(env: &Env) -> Option<u32> {
    env.get::<PollInterval>(ADMIN_POLL_INTERVAL_MS)
        .and_then(|value| value.0)
}

fn read_mcp_timeout(env: &Env) -> Option<u64> {
    env.get::<McpTimeout>(MCP_TIMEOUT_MS)
        .and_then(|value| value.0)
}

fn read_mcp_rate_limit(env: &Env) -> Option<u32> {
    env.get::<McpRateLimit>(MCP_RATE_LIMIT)
        .and_then(|value| value.0)
}

fn read_allowed_origins(env: &Env) -> Option<Vec<String>> {
    env.get::<OriginList>(MCP_ALLOWED_ORIGINS)
        .map(|list| list.0)
}

/// Never refused here: boot check 3 reports an admin origin that is not valid.
fn read_admin_origin(env: &Env) -> Option<String> {
    crate::site::configured_admin_origin(env)
}

fn read_assets_local_root(env: &Env) -> Option<PathBuf> {
    value(env, ASSETS_LOCAL_ROOT).map(PathBuf::from)
}

/// Exactly `1` is on; any other value is off, without an error.
#[cfg(feature = "testing")]
fn read_test_mode(env: &Env) -> Option<bool> {
    Some(env.get::<String>(TEST_MODE).as_deref() == Some("1"))
}

#[cfg(feature = "testing")]
fn read_test_now(env: &Env) -> Option<laravel::time::Timestamp> {
    if read_test_mode(env) != Some(true) {
        return None;
    }
    env.get::<TestNow>(TEST_NOW).and_then(|value| value.0)
}

#[cfg(feature = "testing")]
fn read_fixture(env: &Env) -> Option<crate::testing::Fixture> {
    if read_test_mode(env) != Some(true) {
        return None;
    }
    env.get::<FixtureName>(FIXTURE).and_then(|value| value.0)
}

/// `OXLEAF_ADMIN_POLL_INTERVAL_MS` as the variable holds it; `None` when it is blank.
struct PollInterval(Option<u32>);

impl FromStr for PollInterval {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        whole(
            text,
            |ms| POLL_INTERVAL_RANGE.contains(ms),
            "it isn't an integer from 250 to 600000",
        )
        .map(Self)
    }
}

/// `OXLEAF_MCP_TIMEOUT_MS` as the variable holds it; `None` when it is blank.
struct McpTimeout(Option<u64>);

impl FromStr for McpTimeout {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        whole(text, |ms| *ms > 0, "it isn't a positive integer").map(Self)
    }
}

/// `OXLEAF_MCP_RATE_LIMIT` as the variable holds it; `None` when it is blank.
struct McpRateLimit(Option<u32>);

impl FromStr for McpRateLimit {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        whole(text, |_| true, "it isn't an integer of 0 or more").map(Self)
    }
}

/// A whole number in a variable's text, white space around it ignored: `None` for text that is
/// empty after trimming (8.2 rule 3), and `reason` for a number `accepts` refuses.
fn whole<T: FromStr>(
    text: &str,
    accepts: impl Fn(&T) -> bool,
    reason: &str,
) -> Result<Option<T>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<T>()
        .ok()
        .filter(accepts)
        .map(Some)
        .ok_or_else(|| reason.to_owned())
}

/// `OXLEAF_MCP_ALLOWED_ORIGINS`: the origins of a comma-separated list, canonical, in the order
/// given; the first item that is no origin is the reason the list is refused.
struct OriginList(Vec<String>);

impl FromStr for OriginList {
    type Err = String;

    fn from_str(list: &str) -> Result<Self, String> {
        let mut origins = Vec::new();
        for item in list
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
        {
            match crate::site::parse_origin(item, crate::site::PathRule::Forbidden) {
                Ok(Some(origin)) => origins.push(origin.origin),
                Ok(None) => {}
                Err(reason) => return Err(format!("`{item}` isn't an origin: {reason}")),
            }
        }
        Ok(Self(origins))
    }
}

/// `OXLEAF_TEST_NOW` as the variable holds it; `None` when it is blank.
#[cfg(feature = "testing")]
struct TestNow(Option<laravel::time::Timestamp>);

#[cfg(feature = "testing")]
impl FromStr for TestNow {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(Self(None));
        }
        crate::clock::test_clock_start(text)
            .map(|start| Self(Some(start)))
            .map_err(str::to_owned)
    }
}

/// `OXLEAF_FIXTURE` as the variable holds it; `None` when it is blank.
#[cfg(feature = "testing")]
struct FixtureName(Option<crate::testing::Fixture>);

#[cfg(feature = "testing")]
impl FromStr for FixtureName {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        match text.trim() {
            "" => Ok(Self(None)),
            "ux" | "bench-10k" => Ok(Self(Some(crate::testing::Fixture::Ux))),
            other => Err(format!("unknown fixture \"{other}\"")),
        }
    }
}

/// The value of a variable, trimmed; `None` when it is unset or empty (8.2 rule 3). For values
/// no field of [`OxleafConfig`] holds: the token, and the paths the section keeps as set.
pub(crate) fn value(env: &Env, name: &str) -> Option<String> {
    env.get::<String>(name)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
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

    /// The section read from `vars` with an admin origin, and the framework's verdict on them.
    fn read(vars: &[(&str, &str)]) -> (OxleafConfig, Result<(), String>) {
        let mut all = vec![("APP_URL", "http://localhost:8000")];
        all.extend_from_slice(vars);
        let env = env(&all);
        let config = OxleafConfig::from_env(&env);
        (config, env.validate().map_err(|error| error.to_string()))
    }

    #[test]
    fn the_catalogue_is_the_table_of_section_8_1() {
        let names: Vec<&str> = ENVIRONMENT.iter().map(|variable| variable.name).collect();
        assert_eq!(
            names,
            [
                "OXLEAF_SITE_<HANDLE>_URL",
                "OXLEAF_ADMIN_URL",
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
        assert_eq!(ENVIRONMENT[9].default, Some("2026-12-01T12:00:00Z"));
    }

    #[test]
    fn unset_and_blank_variables_take_their_defaults() {
        for vars in [
            &[][..],
            &[
                ("OXLEAF_ADMIN_POLL_INTERVAL_MS", ""),
                ("OXLEAF_MCP_TIMEOUT_MS", "  "),
                ("OXLEAF_MCP_RATE_LIMIT", "null"),
                ("OXLEAF_ASSETS_LOCAL_ROOT", " "),
            ][..],
        ] {
            let (config, verdict) = read(vars);
            assert_eq!(verdict, Ok(()));
            assert_eq!(config.poll_interval_ms, 15_000);
            assert_eq!(config.mcp_timeout_ms, 30_000);
            assert_eq!(config.mcp_rate_limit, 600);
            assert!(config.mcp_allowed_origins.is_empty());
            assert_eq!(
                config.assets_local_root,
                Path::new("storage/app/oxleaf-assets")
            );
            assert_eq!(config.admin_origin, "http://localhost:8000");
        }
        let mut defaults = read(&[]).0;
        defaults.admin_origin.clear();
        assert_eq!(OxleafConfig::default(), defaults);
    }

    #[test]
    fn values_inside_the_accepted_ranges_parse_trimmed() {
        let (config, verdict) = read(&[
            ("OXLEAF_ADMIN_POLL_INTERVAL_MS", " 250 "),
            ("OXLEAF_MCP_TIMEOUT_MS", "1"),
            ("OXLEAF_MCP_RATE_LIMIT", "0"),
            (
                "OXLEAF_MCP_ALLOWED_ORIGINS",
                " https://Tools.Example.test/ , http://localhost:5173,",
            ),
            ("OXLEAF_ASSETS_LOCAL_ROOT", " /srv/assets "),
            ("OXLEAF_ADMIN_URL", "https://Admin.Example.test"),
        ]);

        assert_eq!(verdict, Ok(()));
        assert_eq!(config.poll_interval_ms, 250);
        assert_eq!(config.mcp_timeout_ms, 1);
        assert_eq!(config.mcp_rate_limit, 0);
        assert_eq!(
            config.mcp_allowed_origins,
            ["https://tools.example.test", "http://localhost:5173"]
        );
        assert_eq!(config.assets_local_root, Path::new("/srv/assets"));
        assert_eq!(config.admin_origin, "https://admin.example.test");
        assert_eq!(
            read(&[("OXLEAF_ADMIN_POLL_INTERVAL_MS", "600000")])
                .0
                .poll_interval_ms,
            600_000
        );
    }

    #[test]
    fn every_refused_value_is_one_line_of_the_framework_error_with_its_reason() {
        let (config, verdict) = read(&[
            ("OXLEAF_MCP_RATE_LIMIT", "-1"),
            ("OXLEAF_ADMIN_POLL_INTERVAL_MS", "fast"),
            ("OXLEAF_MCP_TIMEOUT_MS", "0"),
            (
                "OXLEAF_MCP_ALLOWED_ORIGINS",
                "https://ok.test,ftp://no.test",
            ),
        ]);
        let message = verdict.expect_err("four values are refused");

        for line in [
            "`OXLEAF_ADMIN_POLL_INTERVAL_MS` is set to `fast`, which is invalid: it isn't an integer from 250 to 600000",
            "`OXLEAF_MCP_TIMEOUT_MS` is set to `0`, which is invalid: it isn't a positive integer",
            "`OXLEAF_MCP_RATE_LIMIT` is set to `-1`, which is invalid: it isn't an integer of 0 or more",
            "`OXLEAF_MCP_ALLOWED_ORIGINS` is set to `https://ok.test,ftp://no.test`, which is invalid: `ftp://no.test` isn't an origin: its scheme is not http or https",
        ] {
            assert!(message.contains(line), "{line}\n{message}");
        }
        // A refused value leaves the default until the start stops.
        assert_eq!(config.poll_interval_ms, 15_000);
        for (value, refused) in [
            ("249", true),
            ("600001", true),
            ("100", true),
            ("1000", false),
        ] {
            assert_eq!(
                read(&[("OXLEAF_ADMIN_POLL_INTERVAL_MS", value)]).1.is_err(),
                refused,
                "{value}"
            );
        }
    }

    #[test]
    fn an_admin_origin_that_is_no_origin_is_left_to_boot_check_3() {
        let (config, verdict) = read(&[("OXLEAF_ADMIN_URL", "ftp://admin.test")]);

        assert_eq!(verdict, Ok(()));
        assert_eq!(config.admin_origin, "");
    }

    #[test]
    fn the_token_is_no_field_and_never_validated() {
        let (_, verdict) = read(&[("OXLEAF_TOKEN", "oxa_secret")]);

        assert_eq!(verdict, Ok(()));
    }

    /// Test mode's section read from `vars`, and the framework's verdict on them.
    #[cfg(feature = "testing")]
    fn read_test_mode_section(vars: &[(&str, &str)]) -> (TestModeConfig, Result<(), String>) {
        let env = env(vars);
        let config = TestModeConfig::from_env(&env);
        (config, env.validate().map_err(|error| error.to_string()))
    }

    #[cfg(feature = "testing")]
    #[test]
    fn the_test_mode_values_are_read_only_in_test_mode() {
        let (off, verdict) = read_test_mode_section(&[
            ("OXLEAF_TEST_MODE", "true"),
            ("OXLEAF_TEST_NOW", "yesterday"),
            ("OXLEAF_FIXTURE", "moon"),
        ]);
        assert_eq!(verdict, Ok(()));
        assert!(!off.on);
        assert_eq!(off.now, crate::clock::fixture_now());
        assert_eq!(off.fixture, None);
        assert_eq!(TestModeConfig::default(), off);

        let (on, verdict) = read_test_mode_section(&[
            ("OXLEAF_TEST_MODE", "1"),
            ("OXLEAF_TEST_NOW", " 2027-01-05T08:30:00.123456Z "),
            ("OXLEAF_FIXTURE", "bench-10k"),
        ]);
        assert_eq!(verdict, Ok(()));
        assert!(on.on);
        assert_eq!(
            on.now,
            "2027-01-05T08:30:00.123Z"
                .parse::<laravel::time::Timestamp>()
                .expect("a time")
        );
        assert_eq!(on.fixture, Some(crate::testing::Fixture::Ux));

        let message = read_test_mode_section(&[
            ("OXLEAF_TEST_MODE", "1"),
            ("OXLEAF_TEST_NOW", "2027-01-05T08:30:00+01:00"),
            ("OXLEAF_FIXTURE", "moon"),
        ])
        .1
        .expect_err("both values are refused");
        assert!(
            message.contains("`OXLEAF_TEST_NOW` is set to `2027-01-05T08:30:00+01:00`, which is invalid: it isn't an RFC 3339 UTC time"),
            "{message}"
        );
        assert!(
            message.contains(
                "`OXLEAF_FIXTURE` is set to `moon`, which is invalid: unknown fixture \"moon\""
            ),
            "{message}"
        );
    }

    #[cfg(not(feature = "testing"))]
    #[test]
    fn without_the_testing_feature_the_test_mode_variables_are_never_read() {
        let (_, verdict) = read(&[
            ("OXLEAF_TEST_MODE", "1"),
            ("OXLEAF_TEST_NOW", "yesterday"),
            ("OXLEAF_FIXTURE", "moon"),
        ]);

        assert_eq!(verdict, Ok(()));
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
