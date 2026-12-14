//! Public site interface strings. The app embeds one source catalogue and any translations
//! with `include_str!`. All JSON, message syntax and fallback routes are checked at boot.
//! Each site keeps only its resolved messages and a report of missing translations.

mod message;
mod read;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use base64ct::{Base64UrlUnpadded, Encoding};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use self::message::{Arguments, Message};
pub use self::read::{MissingString, StringsMissing, StringsReport};
use super::canonical_locale;
use crate::Oxleaf;

/// The catalogues declared in `src/oxleaf.rs`. The source defines the keys and arguments.
/// Translations may be incomplete. Each file is JSON embedded in the binary.
#[derive(Debug)]
pub struct StringFiles {
    source: (&'static str, &'static str),
    locales: Vec<(&'static str, &'static str)>,
    sites: Vec<(&'static str, &'static str)>,
    fallbacks: BTreeMap<&'static str, Vec<&'static str>>,
}

impl Oxleaf {
    /// Registers the source locale and its JSON file. Each dotted key has `text`, a
    /// `description` for translators, and an optional `editable` flag. All files are read-only.
    ///
    /// ```ignore
    /// ox.strings("en", include_str!("../resources/strings/en.json"))
    ///     .locale("nl", include_str!("../resources/strings/nl.json"));
    /// ```
    pub fn strings(&mut self, locale: &'static str, source: &'static str) -> &mut StringFiles {
        self.strings.insert(StringFiles {
            source: (locale, source),
            locales: Vec::new(),
            sites: Vec::new(),
            fallbacks: BTreeMap::new(),
        })
    }
}

impl StringFiles {
    /// Fixture sites replace all site handles. Keep the app's catalogues for its templates,
    /// leaving behind the overlays and fallback lists bound to those original handles.
    #[cfg(feature = "testing")]
    pub(crate) fn for_fixture(&self) -> Self {
        Self {
            source: self.source,
            locales: self.locales.clone(),
            sites: Vec::new(),
            fallbacks: BTreeMap::new(),
        }
    }

    /// Adds a translation file, a map from key to text. An empty value falls through.
    /// Use `{"empty": true}` to display nothing deliberately.
    pub fn locale(&mut self, locale: &'static str, json: &'static str) -> &mut Self {
        self.locales.push((locale, json));
        self
    }

    /// Overrides strings on one site, ahead of that site's locale file.
    pub fn site(&mut self, site: &'static str, json: &'static str) -> &mut Self {
        self.sites.push((site, json));
        self
    }

    /// Replaces the base-language and group-primary steps for one site. The site's own
    /// locale is always checked first and the source text last. These are direct lookups,
    /// never references to another site's fallback chain.
    pub fn fallbacks(
        &mut self,
        site: &'static str,
        locales: impl IntoIterator<Item = &'static str>,
    ) -> &mut Self {
        self.fallbacks.insert(site, locales.into_iter().collect());
        self
    }

    /// Sites arrive in declaration order. The first declared locale is primary in each group.
    pub(crate) fn compile<'a>(
        &self,
        sites: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
    ) -> Result<BTreeMap<String, SiteStrings>, String> {
        let mut primary = HashMap::new();
        let sites: BTreeMap<_, _> = sites
            .map(|(site, group, locale)| (site, (locale, *primary.entry(group).or_insert(locale))))
            .collect();

        let source_locale = canonical(self.source.0)?;
        let source = source_file(&source_locale, self.source.1)?;
        let mut locales = BTreeMap::new();
        for &(name, json) in &self.locales {
            let locale = canonical(name)?;
            if locale == source_locale || locales.contains_key(&locale) {
                return Err(format!("duplicate locale file `{locale}`"));
            }
            locales.insert(locale.clone(), translations(&locale, json, &source)?);
        }
        let mut overrides = BTreeMap::new();
        for &(site, json) in &self.sites {
            let (locale, _) = sites
                .get(site)
                .ok_or_else(|| format!("unknown site `{site}`"))?;
            if overrides
                .insert(site, translations(locale, json, &source)?)
                .is_some()
            {
                return Err(format!("duplicate overlay for site `{site}`"));
            }
        }
        for site in self.fallbacks.keys() {
            if !sites.contains_key(site) {
                return Err(format!("fallbacks for unknown site `{site}`"));
            }
        }

        let mut resolved = BTreeMap::new();
        for (site, (locale, primary)) in sites {
            let chain = self.chain(site, locale, primary)?;
            let overlay = overrides.get(site);
            let mut messages = BTreeMap::new();
            let mut missing = Vec::new();
            for (key, entry) in &source {
                let mut selected = overlay.and_then(|table| table.get(key));
                if selected.is_none() {
                    for (level, language) in &chain {
                        let found = if *language == source_locale {
                            Some(&entry.message)
                        } else {
                            locales.get(language).and_then(|table| table.get(key))
                        };
                        if let Some(message) = found {
                            if *level != "locale" {
                                missing.push(entry.missing(key, level, language));
                            }
                            selected = Some(message);
                            break;
                        }
                    }
                }
                let message = selected.unwrap_or_else(|| {
                    missing.push(entry.missing(key, "source", &source_locale));
                    &entry.message
                });
                messages.insert(key.clone(), message.clone());
            }
            resolved.insert(site.to_owned(), SiteStrings::new(site, messages, missing)?);
        }
        Ok(resolved)
    }

    fn chain(
        &self,
        site: &str,
        locale: &str,
        primary: &str,
    ) -> Result<Vec<(&'static str, String)>, String> {
        let mut chain = vec![("locale", locale.to_owned())];
        if let Some(custom) = self.fallbacks.get(site) {
            for name in custom {
                let next = canonical(name)?;
                if chain.iter().any(|(_, seen)| *seen == next) {
                    return Err(format!("repeated fallback `{next}` for site `{site}`"));
                }
                chain.push(("configured", next));
            }
        } else {
            if let Some((base, _)) = locale.split_once('-') {
                chain.push(("language", base.to_owned()));
            }
            if !chain.iter().any(|(_, seen)| seen == primary) {
                chain.push(("group", primary.to_owned()));
            }
        }
        Ok(chain)
    }
}

/// A site's messages, compiled once. Serialization sends just the resolved messages,
/// never source descriptions, the missing report, or other sites' translations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteStrings(Arc<Bundle>);

#[derive(Debug, PartialEq, Eq)]
struct Bundle {
    messages: BTreeMap<String, Message>,
    missing: Vec<MissingString>,
    once_key: String,
}

impl Serialize for SiteStrings {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.messages.serialize(serializer)
    }
}

impl SiteStrings {
    fn new(
        site: &str,
        messages: BTreeMap<String, Message>,
        missing: Vec<MissingString>,
    ) -> Result<Self, String> {
        let bytes = serde_json::to_vec(&messages).map_err(|error| error.to_string())?;
        let version = Base64UrlUnpadded::encode_string(&Sha256::digest(bytes));
        let once_key = format!("oxleaf-strings-{site}-{version}");
        Ok(Self(Arc::new(Bundle {
            messages,
            missing,
            once_key,
        })))
    }

    /// Formats a site's message as plain text with named scalar arguments.
    ///
    /// # Errors
    ///
    /// An unknown key, an absent argument or an invalid plural count.
    pub fn translate(&self, key: &str, args: &Map<String, Value>) -> Result<String, String> {
        let message = self
            .0
            .messages
            .get(key)
            .ok_or_else(|| format!("unknown site string `{key}`"))?;
        message
            .format(args)
            .map_err(|error| format!("`{key}`: {error}"))
    }

    /// Every source key, including those resolved through fallbacks.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.messages.keys().map(String::as_str)
    }

    /// The keys using fallbacks, in key order.
    #[must_use]
    pub fn missing(&self) -> &[MissingString] {
        &self.0.missing
    }

    /// Identifies both the site and the current set of messages for client-side reuse.
    #[allow(
        dead_code,
        reason = "only adapters with client-side navigation use this key"
    )]
    pub(crate) fn once_key(&self) -> &str {
        &self.0.once_key
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceText {
    text: String,
    description: String,
    #[serde(default)]
    editable: bool,
}

struct Entry {
    source: SourceText,
    message: Message,
    arguments: Arguments,
}

impl Entry {
    fn missing(&self, key: &str, fallback: &str, locale: &str) -> MissingString {
        MissingString {
            key: key.to_owned(),
            source: self.source.text.clone(),
            description: self.source.description.clone(),
            editable: self.source.editable,
            fallback: fallback.to_owned(),
            fallback_locale: locale.to_owned(),
        }
    }
}

fn canonical(locale: &str) -> Result<String, String> {
    canonical_locale(locale).ok_or_else(|| format!("invalid string locale `{locale}`"))
}

pub(crate) fn valid_key(key: &str) -> bool {
    key.contains('.')
        && key.split('.').all(|segment| {
            segment.starts_with(|first: char| first.is_ascii_lowercase())
                && segment
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        })
}

fn source_file(locale: &str, json: &str) -> Result<BTreeMap<String, Entry>, String> {
    let source = file::<SourceText>(locale, json)?;
    let rules = message::rules(locale)?;
    let mut entries = BTreeMap::new();
    for (key, source) in source {
        if !valid_key(&key) {
            return Err(format!(
                "expected a namespaced lower_snake_case key, found `{key}`"
            ));
        }
        if source.text.trim().is_empty() || source.description.trim().is_empty() {
            return Err(format!("`{key}` needs source text and a description"));
        }
        let (message, arguments) = Message::compile(&source.text, locale, &rules)
            .map_err(|error| format!("{locale} `{key}`: {error}"))?;
        entries.insert(
            key,
            Entry {
                source,
                message,
                arguments,
            },
        );
    }
    Ok(entries)
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Translation {
    Text(String),
    Empty { empty: bool },
}

fn translations(
    locale: &str,
    json: &str,
    source: &BTreeMap<String, Entry>,
) -> Result<BTreeMap<String, Message>, String> {
    let translations = file::<Translation>(locale, json)?;
    let rules = message::rules(locale)?;
    let mut entries = BTreeMap::new();
    for (key, value) in translations {
        let Some(entry) = source.get(&key) else {
            return Err(format!("{locale}: unknown site string `{key}`"));
        };
        let message = match value {
            Translation::Text(text) if text.is_empty() => continue,
            Translation::Text(text) => {
                let (message, arguments) = Message::compile(&text, locale, &rules)
                    .map_err(|error| format!("{locale} `{key}`: {error}"))?;
                if arguments != entry.arguments {
                    return Err(format!(
                        "{locale} `{key}`: arguments differ from the source"
                    ));
                }
                message
            }
            Translation::Empty { empty: true } => Message::Text(String::new()),
            Translation::Empty { empty: false } => {
                return Err(format!("{locale} `{key}`: expected `empty: true`"));
            }
        };
        entries.insert(key, message);
    }
    Ok(entries)
}

/// A duplicate key is a translation silently lost with a regular JSON map.
fn file<T: serde::de::DeserializeOwned>(
    locale: &str,
    json: &str,
) -> Result<BTreeMap<String, T>, String> {
    struct File<T>(std::marker::PhantomData<T>);

    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for File<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a JSON object of site strings")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, T>()? {
                if entries.insert(key.clone(), value).is_some() {
                    return Err(serde::de::Error::custom(format!(
                        "duplicate site string `{key}`"
                    )));
                }
            }
            Ok(entries)
        }
    }

    let mut parser = serde_json::Deserializer::from_str(json);
    let entries = serde::Deserializer::deserialize_map(&mut parser, File(std::marker::PhantomData))
        .map_err(|error| format!("{locale}: {error}"))?;
    parser.end().map_err(|error| format!("{locale}: {error}"))?;
    Ok(entries)
}
