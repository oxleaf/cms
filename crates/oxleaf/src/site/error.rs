//! The errors of the boot validation of sites.

use std::fmt;

/// One problem with the site groups, the sites or their environment, found at boot. The boot
/// failure message lists each as `<code>: <message>`, and the test kit returns them as values.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SiteConfigError {
    /// A stable code, such as `site.url_missing`.
    pub code: &'static str,
    /// The handle of the site group the problem is about; `None` when it is about no group.
    pub site_group: Option<String>,
    /// The handle of the site the problem is about; `None` when it is about no single site.
    pub site: Option<String>,
    /// The environment variable, for the url codes.
    pub variable: Option<String>,
    /// The human-readable description of the problem.
    pub message: String,
}

impl fmt::Display for SiteConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SiteConfigError {}

/// The boot error of an invalid site configuration (boot check 3): every error, in the order of the
/// checks. Its message starts with `oxleaf: ` and holds each error on its own line as `<code>:
/// <message>`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SiteConfigErrors(pub Vec<SiteConfigError>);

impl fmt::Display for SiteConfigErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "oxleaf: the sites are invalid:")?;
        for error in &self.0 {
            write!(f, "\n{error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for SiteConfigErrors {}

/// The codes of the site configuration errors.
pub(crate) mod code {
    pub(crate) const NO_GROUPS: &str = "site.no_groups";
    pub(crate) const GROUP_EMPTY: &str = "site.group_empty";
    pub(crate) const HANDLE_INVALID: &str = "site.handle_invalid";
    pub(crate) const GROUP_DUPLICATE: &str = "site.group_duplicate";
    pub(crate) const DUPLICATE: &str = "site.duplicate";
    pub(crate) const LOCALE_MISSING: &str = "site.locale_missing";
    pub(crate) const LOCALE_INVALID: &str = "site.locale_invalid";
    pub(crate) const PREFIX_INVALID: &str = "site.prefix_invalid";
    pub(crate) const ROBOTS_INVALID: &str = "site.robots_invalid";
    pub(crate) const STRINGS_INVALID: &str = "site.strings_invalid";
    pub(crate) const PREFIX_RESERVED: &str = "site.prefix_reserved";
    pub(crate) const FOLLOWS_UNKNOWN: &str = "site.follows_unknown";
    pub(crate) const FOLLOWS_OTHER_GROUP: &str = "site.follows_other_group";
    pub(crate) const FOLLOWS_SELF: &str = "site.follows_self";
    pub(crate) const FOLLOWS_CHAIN: &str = "site.follows_chain";
    pub(crate) const URL_MISSING: &str = "site.url_missing";
    pub(crate) const URL_INVALID: &str = "site.url_invalid";
    pub(crate) const ADDRESS_DUPLICATE: &str = "site.address_duplicate";
    pub(crate) const ADMIN_URL_INVALID: &str = "site.admin_url_invalid";
    pub(crate) const MIXED_ROUTABILITY: &str = "tree.mixed_routability";
}

impl SiteConfigError {
    /// An error that names nothing.
    pub(crate) fn general(code: &'static str, message: String) -> SiteConfigError {
        SiteConfigError {
            code,
            site_group: None,
            site: None,
            variable: None,
            message,
        }
    }

    /// An error that names a site group.
    pub(crate) fn group(code: &'static str, group: &str, message: String) -> SiteConfigError {
        SiteConfigError {
            site_group: Some(group.to_owned()),
            ..SiteConfigError::general(code, message)
        }
    }

    /// An error that names a site.
    pub(crate) fn site(code: &'static str, site: &str, message: String) -> SiteConfigError {
        SiteConfigError {
            site: Some(site.to_owned()),
            ..SiteConfigError::general(code, message)
        }
    }

    /// An error that names an environment variable, and the site it belongs to if any.
    pub(crate) fn variable(
        code: &'static str,
        site: Option<&str>,
        variable: &str,
        message: String,
    ) -> SiteConfigError {
        SiteConfigError {
            site: site.map(str::to_owned),
            variable: Some(variable.to_owned()),
            ..SiteConfigError::general(code, message)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_boot_message_starts_with_oxleaf_and_has_one_code_and_text_per_line() {
        let errors = SiteConfigErrors(vec![
            SiteConfigError::site(code::LOCALE_INVALID, "alpha-nl", "a text".to_owned()),
            SiteConfigError::variable(
                code::URL_MISSING,
                Some("beta-en"),
                "OXLEAF_SITE_BETA_EN_URL",
                "another text".to_owned(),
            ),
        ]);

        let message = errors.to_string();
        let lines: Vec<&str> = message.lines().collect();

        assert!(message.starts_with("oxleaf: "), "{message}");
        assert_eq!(
            lines[1..],
            [
                "site.locale_invalid: a text",
                "site.url_missing: another text"
            ]
        );
    }
}
