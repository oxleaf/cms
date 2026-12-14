//! The site's ICU MessageFormat subset. Compile once so clients and templates execute the
//! same branches, with the rules of the locale that supplied the text (also for fallbacks).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use icu_locale_core::Locale;
use icu_plurals::{PluralCategory, PluralRules};
use serde::Serialize;
use serde_json::{Map, Value};

/// A string without substitutions costs only the text on the wire.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(super) enum Message {
    Text(String),
    Pattern { locale: String, parts: Vec<Part> },
}

/// The serialized instructions understood by `@oxleaf/core`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Part {
    Text(String),
    Argument(String),
    Select(Choice),
    Plural(Choice),
    Pound,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Choice {
    name: String,
    cases: BTreeMap<String, Vec<Part>>,
}

pub(super) type Arguments = BTreeSet<(String, &'static str)>;

pub(super) fn rules(locale: &str) -> Result<PluralRules, String> {
    let tag = locale
        .parse::<Locale>()
        .map_err(|error| error.to_string())?;
    PluralRules::try_new_cardinal(tag.into()).map_err(|error| error.to_string())
}

impl Message {
    pub(super) fn compile(
        text: &str,
        locale: &str,
        rules: &PluralRules,
    ) -> Result<(Self, Arguments), String> {
        if !text.contains(['{', '}', '\'']) {
            return Ok((Self::Text(text.to_owned()), Arguments::new()));
        }
        let mut parser = Parser {
            rest: text,
            rules,
            arguments: Arguments::new(),
        };
        let mut parts = parser.parts(0, false)?;
        let message = match parts.as_mut_slice() {
            [Part::Text(text)] => Self::Text(std::mem::take(text)),
            _ => Self::Pattern {
                locale: locale.to_owned(),
                parts,
            },
        };
        Ok((message, parser.arguments))
    }

    pub(super) fn format(&self, arguments: &Map<String, Value>) -> Result<String, String> {
        match self {
            Self::Text(text) => Ok(text.clone()),
            Self::Pattern { locale, parts } => {
                let mut output = String::new();
                render(parts, &rules(locale)?, arguments, "", &mut output)?;
                Ok(output)
            }
        }
    }
}

fn category_name(category: PluralCategory) -> &'static str {
    match category {
        PluralCategory::Zero => "zero",
        PluralCategory::One => "one",
        PluralCategory::Two => "two",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        PluralCategory::Other => "other",
    }
}

struct Parser<'a> {
    rest: &'a str,
    rules: &'a PluralRules,
    arguments: Arguments,
}

impl Parser<'_> {
    /// A nested message ends at the closing brace of its case. Limit recursion at boot before
    /// either the Rust renderer or the client can see a deeply nested input.
    fn parts(&mut self, depth: u8, plural: bool) -> Result<Vec<Part>, String> {
        if depth > 16 {
            return Err("message nested more than 16 levels".into());
        }
        let mut parts = Vec::new();
        let mut text = String::new();
        while let Some(c) = self.next() {
            match c {
                '}' if depth == 0 => return Err("unmatched closing brace".into()),
                '}' => {
                    if !text.is_empty() {
                        parts.push(Part::Text(text));
                    }
                    return Ok(parts);
                }
                '{' | '#' if c == '{' || plural => {
                    if !text.is_empty() {
                        parts.push(Part::Text(std::mem::take(&mut text)));
                    }
                    parts.push(if c == '#' {
                        Part::Pound
                    } else {
                        self.argument(depth, plural)?
                    });
                }
                '\'' if self.take('\'') => text.push('\''),
                '\'' if self.rest.starts_with(['{', '}'])
                    || (plural && self.rest.starts_with('#')) =>
                {
                    loop {
                        match self.next() {
                            Some('\'') if self.take('\'') => text.push('\''),
                            Some('\'') => break,
                            Some(c) => text.push(c),
                            None => return Err("unclosed quoted text".into()),
                        }
                    }
                }
                _ => text.push(c),
            }
        }
        if depth != 0 {
            return Err("unclosed case".into());
        }
        if !text.is_empty() {
            parts.push(Part::Text(text));
        }
        Ok(parts)
    }

    fn argument(&mut self, depth: u8, plural: bool) -> Result<Part, String> {
        let name = self.word()?;
        if self.take('}') {
            self.arguments.insert((name.clone(), "value"));
            return Ok(Part::Argument(name));
        }
        self.expect(',')?;
        let kind = match self.word()?.as_str() {
            "plural" => "plural",
            "select" => "select",
            _ => return Err("expected plural or select".into()),
        };
        self.expect(',')?;
        self.arguments.insert((name.clone(), kind));
        let mut cases = BTreeMap::new();
        loop {
            self.rest = self.rest.trim_start();
            if self.take('}') {
                break;
            }
            let key = if kind == "plural" && self.take('=') {
                let number = self.word()?;
                if !number
                    .parse::<u64>()
                    .is_ok_and(|n| n <= 9_007_199_254_740_991 && n.to_string() == number)
                {
                    return Err(format!("invalid exact count `={number}`"));
                }
                format!("={number}")
            } else {
                let key = self.word()?;
                if kind == "plural" && PluralCategory::get_for_cldr_string(&key).is_none() {
                    return Err(format!("unknown plural category `{key}`"));
                }
                key
            };
            self.expect('{')?;
            let branch = self.parts(depth + 1, plural || kind == "plural")?;
            if cases.insert(key.clone(), branch).is_some() {
                return Err(format!("duplicate case `{key}`"));
            }
        }
        if !cases.contains_key("other") {
            return Err(format!("`{name}` needs an `other` case"));
        }
        if kind == "plural" {
            for category in self.rules.categories().map(category_name) {
                if !cases.contains_key(category) {
                    return Err(format!("`{name}` needs a `{category}` plural case"));
                }
            }
            Ok(Part::Plural(Choice { name, cases }))
        } else {
            Ok(Part::Select(Choice { name, cases }))
        }
    }

    fn word(&mut self) -> Result<String, String> {
        self.rest = self.rest.trim_start();
        let end = self
            .rest
            .find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-'))
            .unwrap_or(self.rest.len());
        if end == 0 {
            return Err("expected an argument name or selector".into());
        }
        let word = self.rest[..end].to_owned();
        self.rest = self.rest[end..].trim_start();
        Ok(word)
    }

    fn next(&mut self) -> Option<char> {
        let c = self.rest.chars().next()?;
        self.rest = &self.rest[c.len_utf8()..];
        Some(c)
    }

    fn take(&mut self, c: char) -> bool {
        if let Some(rest) = self.rest.strip_prefix(c) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        if self.take(c) {
            Ok(())
        } else {
            Err(format!("expected `{c}`"))
        }
    }
}

fn render(
    parts: &[Part],
    rules: &PluralRules,
    arguments: &Map<String, Value>,
    pound: &str,
    output: &mut String,
) -> Result<(), String> {
    let argument = |name: &str| {
        arguments
            .get(name)
            .filter(|value| value.is_string() || value.is_boolean() || value.is_number())
            .ok_or_else(|| format!("expected a string, number or boolean for `{name}`"))
    };
    for part in parts {
        match part {
            Part::Text(text) => output.push_str(text),
            Part::Argument(name) => output.push_str(&scalar(argument(name)?)),
            Part::Pound => output.push_str(pound),
            Part::Select(Choice { name, cases }) => {
                let branch = cases
                    .get(scalar(argument(name)?).as_ref())
                    .unwrap_or(&cases["other"]);
                render(branch, rules, arguments, pound, output)?;
            }
            Part::Plural(Choice { name, cases }) => {
                let value = argument(name)?;
                if !value.is_number() {
                    return Err(format!("expected a number for `{name}`"));
                }
                let count = scalar(value);
                let operands = count
                    .parse::<fixed_decimal::Decimal>()
                    .map_err(|_| format!("invalid count for `{name}`"))?;
                let branch = cases
                    .get(&format!("={count}"))
                    .or_else(|| cases.get(category_name(rules.category_for(&operands))))
                    .unwrap_or(&cases["other"]);
                render(branch, rules, arguments, &count, output)?;
            }
        }
    }
    Ok(())
}

/// JSON distinguishes `1.0` and `1`. JavaScript uses the same spelling for both.
fn scalar(value: &Value) -> Cow<'_, str> {
    match value {
        Value::String(s) => Cow::Borrowed(s),
        Value::Number(number) if number.is_f64() => {
            let mut text = number.to_string();
            if text.ends_with(".0") {
                text.truncate(text.len() - 2);
            }
            if text == "-0" {
                return Cow::Borrowed("0");
            }
            Cow::Owned(text)
        }
        _ => Cow::Owned(value.to_string()),
    }
}
