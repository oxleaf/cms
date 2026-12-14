//! Developer tools for the site's own source files. No command writes translations.

use std::collections::BTreeSet;
use std::path::Path;

use laravel::console::{Command, Console, clap};
use serde_json::json;

use super::output::Output;
use crate::site::SiteRegistry;

/// List literal site string keys in components and templates under resources.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:strings:extract")]
pub(crate) struct StringsExtract {
    /// Print compact JSON also on a terminal.
    #[arg(long)]
    json: bool,
}

impl Command for StringsExtract {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let keys = extract(&laravel::config().app.resource_path(""))?;
        Output::new(self.json).success(console, &json!({ "keys": keys }));
        Ok(0)
    }
}

/// Report missing translations, unknown keys and possibly unused keys. Exit 10 for missing or unknown keys.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:strings:check")]
pub(crate) struct StringsCheck {
    /// Print compact JSON also on a terminal.
    #[arg(long)]
    json: bool,
}

impl Command for StringsCheck {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let sites = laravel::resolve::<SiteRegistry>().await?;
        let used = extract(&laravel::config().app.resource_path(""))?;
        let mut keys = BTreeSet::new();
        let mut missing = Vec::new();
        for site in sites.sites() {
            if let Some(strings) = site.strings() {
                keys.extend(strings.keys());
                if !strings.missing().is_empty() {
                    missing.push(json!({
                        "site": site.handle(), "locale": site.locale(), "items": strings.missing()
                    }));
                }
            }
        }
        let used: BTreeSet<_> = used.iter().map(String::as_str).collect();
        let unused: Vec<_> = keys.difference(&used).collect();
        let unknown: Vec<_> = used.difference(&keys).collect();
        Output::new(self.json).success(
            console,
            &json!({
                "missing": missing, "unknown": unknown, "unused": unused
            }),
        );
        Ok(if missing.is_empty() && unknown.is_empty() {
            0
        } else {
            10
        })
    }
}

/// Visit only regular files in the project's resources tree. A missing resources directory is
/// normal in an app that does not ship views or a frontend.
fn extract(root: &Path) -> laravel::Result<BTreeSet<String>> {
    let mut keys = BTreeSet::new();
    if root.try_exists()? {
        collect(root, &mut keys)?;
    }
    Ok(keys)
}

fn collect(dir: &Path, keys: &mut BTreeSet<String>) -> laravel::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            collect(&path, keys)?;
        } else if kind.is_file() {
            let function = match path.extension().and_then(|extension| extension.to_str()) {
                Some("vue" | "tsx") => "t",
                Some("html" | "jinja" | "jinja2") => "oxleaf_t",
                _ => continue,
            };
            let source = std::fs::read_to_string(&path)?;
            calls(&source, function, keys);
        }
    }
    Ok(())
}

/// Skip template and script comments so a disabled call cannot fail a translation check.
/// A URL such as `https://…` in an HTML attribute does not start a line comment.
fn calls(source: &str, function: &str, keys: &mut BTreeSet<String>) {
    let mut start = 0;
    for (index, c) in source.char_indices() {
        if index < start || !matches!(c, '<' | '{' | '/') {
            continue;
        }
        let rest = &source[index..];
        let (open, close) = if rest.starts_with("<!--") {
            ("<!--", "-->")
        } else if function == "oxleaf_t" && rest.starts_with("{#") {
            ("{#", "#}")
        } else if function == "t" && rest.starts_with("/*") {
            ("/*", "*/")
        } else if function == "t"
            && rest.starts_with("//")
            && !source[..index].ends_with([':', '"', '\'', '`'])
        {
            ("//", "\n")
        } else {
            continue;
        };
        literal_keys(&source[start..index], function, keys);
        let body = &rest[open.len()..];
        let Some(end) = body.find(close) else {
            return;
        };
        start = index + open.len() + end + close.len();
    }
    literal_keys(&source[start..], function, keys);
}

/// Literal first arguments only. Expressions and dynamic keys cannot be inferred. Hence an
/// unused key is a hint, never a reason to fail the check or delete a translation.
fn literal_keys(source: &str, function: &str, keys: &mut BTreeSet<String>) {
    for (index, _) in source.match_indices(function) {
        if source[..index].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'))
        {
            continue;
        }
        let Some(call) = source[index + function.len()..]
            .trim_start()
            .strip_prefix('(')
        else {
            continue;
        };
        let call = call.trim_start();
        let Some(quote @ ('"' | '\'' | '`')) = call.chars().next() else {
            continue;
        };
        let Some((key, rest)) = call[1..].split_once(quote) else {
            continue;
        };
        if !key.contains(['\\', '$', '\n', '\r']) && rest.trim_start().starts_with([',', ')']) {
            keys.insert(key.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_extract_collects_only_literal_keys() {
        let mut keys = BTreeSet::new();
        calls(
            r#"{{ t("page.title") }} t ( 'cta.open', { n: 1 }) out("x") obj.t("y")
                 <!-- t('old.key') --> /* t('unused.button') */ // t('unused.page')
                 <a href="https://example.test" :title="t('link.label')">
                 t(dynamic) t("part." + id) t(`a.${id}`) t(`page.title`)"#,
            "t",
            &mut keys,
        );
        calls(
            r#"{# oxleaf_t("old.key") #}{{ oxleaf_t('cart.items', count=2) }}"#,
            "oxleaf_t",
            &mut keys,
        );
        assert_eq!(
            keys.into_iter().collect::<Vec<_>>(),
            ["cart.items", "cta.open", "link.label", "page.title"]
        );
    }
}
