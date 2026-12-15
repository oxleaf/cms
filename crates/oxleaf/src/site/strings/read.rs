//! The read-only CLI and MCP view of missing translations.

use serde::{Deserialize, Serialize};

use crate::action::{Error, Handle, Read, ReadCx, ReadMeta};
use crate::query::Page;

/// One page of missing site strings.
#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StringsMissing {
    /// A site visible to this principal, as returned by `schema_describe`.
    pub site: Handle,
    /// The page number, starting at 1.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub page: Option<u32>,
}

/// One key whose text comes from a fallback instead of the site's own locale or overlay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct MissingString {
    /// The namespaced source key.
    pub key: String,
    /// The original message, including its ICU arguments.
    pub source: String,
    /// Context for the translator.
    pub description: String,
    /// The source's editable flag. All files remain read-only.
    pub editable: bool,
    /// Which step supplied the message: `language`, `group`, `configured` or `source`.
    pub fallback: String,
    /// The locale of the message that was used.
    pub fallback_locale: String,
}

/// A site's missing translations, in key order.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct StringsReport {
    /// The requested site.
    pub site: String,
    /// The target language tag.
    pub locale: String,
    /// The missing keys and pagination.
    #[serde(flatten)]
    pub missing: Page<MissingString>,
}

impl Read for StringsMissing {
    type Output = StringsReport;
    const META: ReadMeta = ReadMeta {
        name: "strings_missing",
        struct_name: "StringsMissing",
        title: "List missing site translations",
        description: "Lists missing site strings with source text, translator context and fallback \
                      locale, 50 per page. Choose a site from schema_describe. Translations are \
                      reviewed changes to the site's JSON files.",
        needs: &[],
        user_only: false,
        cli: true,
        mcp: true,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<StringsReport, Error> {
        const PER_PAGE: u32 = 50;
        let access = cx.access().summary(cx.principal()).await;
        let site = cx
            .sites()
            .site(&self.site)
            .filter(|site| access.sites.iter().any(|held| held.site == site.handle()))
            .ok_or_else(|| Error::not_found("site", self.site.as_str()))?;
        let page = self.page.unwrap_or(1);
        if page == 0 {
            return Err(Error::invalid_input(
                "/page",
                "range",
                "The page starts at 1.",
            ));
        }
        let missing = site.strings().map_or(&[][..], super::SiteStrings::missing);
        let skip = usize::try_from(u64::from(page - 1) * u64::from(PER_PAGE)).unwrap_or(usize::MAX);
        Ok(StringsReport {
            site: site.handle().to_owned(),
            locale: site.locale().to_owned(),
            missing: Page {
                items: missing
                    .iter()
                    .skip(skip)
                    .take(PER_PAGE as usize)
                    .cloned()
                    .collect(),
                total: missing.len() as u64,
                page,
                per_page: PER_PAGE,
            },
        })
    }
}
