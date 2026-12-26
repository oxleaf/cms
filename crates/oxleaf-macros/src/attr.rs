//! Parsing the attributes of the derives.
//!
//! Malformed input is a `syn::Error` at the offending tokens, never a panic. Every value keeps the
//! span of its key, so the checks point at what the site wrote.

use proc_macro2::Span;
use quote::ToTokens;
use syn::meta::ParseNestedMeta;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Attribute, Expr, ExprLit, Ident, Lit, LitInt, LitStr, Meta, Path, Token};

use crate::message;

/// `(language, text)` pairs of a `#[label]`, `#[label_plural]`, `#[help]`, a tab or a picker
/// group, in declaration order.
pub(crate) type Pairs = Vec<(String, String)>;

/// The error for a key an attribute does not take.
fn unknown(meta: &ParseNestedMeta<'_>) -> syn::Error {
    let key = meta.path.get_ident().map_or_else(
        || meta.path.to_token_stream().to_string().replace(' ', ""),
        ToString::to_string,
    );
    meta.error(message::unknown_option(&key))
}

/// The name of a nested meta item.
fn key(meta: &ParseNestedMeta<'_>) -> String {
    meta.path
        .get_ident()
        .map(ToString::to_string)
        .unwrap_or_default()
}

/// A flag such as `required`: a name without `= value` or `(...)`. Returns the span of the name.
fn flag(meta: &ParseNestedMeta<'_>) -> syn::Result<Span> {
    if meta.input.peek(Token![=]) || meta.input.peek(syn::token::Paren) {
        return Err(meta.error(message::takes_no_value(&key(meta))));
    }
    Ok(meta.path.span())
}

fn string(meta: &ParseNestedMeta<'_>) -> syn::Result<LitStr> {
    meta.value()?.parse()
}

/// `follows = true` or `follows = false`: the literal.
fn boolean(meta: &ParseNestedMeta<'_>) -> syn::Result<bool> {
    let literal: Lit = meta.value()?.parse()?;
    match literal {
        Lit::Bool(value) => Ok(value.value),
        other => Err(syn::Error::new(other.span(), message::FOLLOWS_LITERAL)),
    }
}

/// The `language = "text"` pairs inside a meta item's parentheses.
fn nested_pairs(meta: &ParseNestedMeta<'_>) -> syn::Result<Pairs> {
    let mut pairs = Pairs::new();
    meta.parse_nested_meta(|pair| {
        pairs.push(language_pair(&pair)?);
        Ok(())
    })?;
    Ok(pairs)
}

/// One `language = "text"` pair.
///
/// A site's own `macro_rules!` that forwards a `$text:literal` or `$text:expr` fragment hands the
/// value over inside an invisible group, one per macro it went through; the string literal inside
/// any number of them is the text. Anything else, forwarded or not, is the same error.
fn language_pair(pair: &ParseNestedMeta<'_>) -> syn::Result<(String, String)> {
    let language = key(pair);
    let is_language = language.len() == 2 && language.bytes().all(|byte| byte.is_ascii_lowercase());
    if !is_language || !pair.input.peek(Token![=]) {
        return Err(pair.error(message::LABEL_PAIRS));
    }
    let mut value: Expr = pair.value()?.parse()?;
    while let Expr::Group(group) = value {
        value = *group.expr;
    }
    match value {
        Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) => Ok((language, text.value())),
        other => Err(syn::Error::new(other.span(), message::LABEL_PAIRS)),
    }
}

/// The pairs of a `#[label(...)]`, `#[label_plural(...)]` or `#[help(...)]` attribute.
pub(crate) fn pairs(attribute: &Attribute) -> syn::Result<Pairs> {
    if !matches!(attribute.meta, Meta::List(_)) {
        return Err(syn::Error::new(
            attribute.path().span(),
            message::LABEL_PAIRS,
        ));
    }
    let mut pairs = Pairs::new();
    attribute.parse_nested_meta(|pair| {
        pairs.push(language_pair(&pair)?);
        Ok(())
    })?;
    Ok(pairs)
}

/// The labels every container and field may carry.
#[derive(Default)]
pub(crate) struct Labels {
    pub(crate) label: Option<Pairs>,
    pub(crate) label_plural: Option<Pairs>,
    pub(crate) help: Option<Pairs>,
}

impl Labels {
    /// Reads `#[label]`, `#[label_plural]` and `#[help]` from attributes; later ones add to
    /// earlier ones.
    pub(crate) fn parse(attributes: &[Attribute]) -> syn::Result<Labels> {
        let mut labels = Labels::default();
        for attribute in attributes {
            let slot = if attribute.path().is_ident("label") {
                &mut labels.label
            } else if attribute.path().is_ident("label_plural") {
                &mut labels.label_plural
            } else if attribute.path().is_ident("help") {
                &mut labels.help
            } else {
                continue;
            };
            slot.get_or_insert_with(Pairs::new)
                .extend(pairs(attribute)?);
        }
        Ok(labels)
    }
}

/// A handle or picker identifier with its label: a tab of `#[tabs]` or a group of `#[picker]`.
pub(crate) struct Named {
    pub(crate) ident: Ident,
    pub(crate) pairs: Pairs,
}

/// The items of `#[tabs(a(en = "..."), b)]` or `#[picker(a(en = "..."), b)]` on a container.
pub(crate) fn named_list(attribute: &Attribute) -> syn::Result<Vec<Named>> {
    let mut items = Vec::new();
    attribute.parse_nested_meta(|meta| {
        let Some(ident) = meta.path.get_ident().cloned() else {
            return Err(meta.error("expected an identifier"));
        };
        let pairs = if meta.input.peek(syn::token::Paren) {
            nested_pairs(&meta)?
        } else if meta.input.peek(Token![=]) {
            return Err(meta.error(message::LABEL_PAIRS));
        } else {
            Pairs::new()
        };
        items.push(Named { ident, pairs });
        Ok(())
    })?;
    Ok(items)
}

/// A string value with the span of its key.
pub(crate) struct Keyed<T> {
    pub(crate) key: Span,
    pub(crate) value: T,
}

fn keyed<T>(meta: &ParseNestedMeta<'_>, value: T) -> Keyed<T> {
    Keyed {
        key: meta.path.span(),
        value,
    }
}

/// The attributes of `#[content_type(...)]`.
#[derive(Default)]
pub(crate) struct ContentTypeAttrs {
    pub(crate) handle: Option<LitStr>,
    pub(crate) children: Vec<Path>,
    pub(crate) non_routable: bool,
    pub(crate) preview: Option<Keyed<LitStr>>,
    pub(crate) page: Option<Keyed<LitStr>>,
    pub(crate) icon: Option<LitStr>,
    /// `follows = false`: the default of the type's own fields on a site that follows another.
    pub(crate) follows: Option<bool>,
}

impl ContentTypeAttrs {
    pub(crate) fn parse(attributes: &[Attribute]) -> syn::Result<ContentTypeAttrs> {
        let mut attrs = ContentTypeAttrs::default();
        for attribute in attributes
            .iter()
            .filter(|a| a.path().is_ident("content_type"))
        {
            attribute.parse_nested_meta(|meta| {
                match key(&meta).as_str() {
                    "handle" => attrs.handle = Some(string(&meta)?),
                    "preview" => attrs.preview = Some(keyed(&meta, string(&meta)?)),
                    "page" => attrs.page = Some(keyed(&meta, string(&meta)?)),
                    "icon" => attrs.icon = Some(string(&meta)?),
                    "follows" => attrs.follows = Some(boolean(&meta)?),
                    "non_routable" => {
                        flag(&meta)?;
                        attrs.non_routable = true;
                    }
                    "children" => attrs.children.extend(paths(&meta)?),
                    _ => return Err(unknown(&meta)),
                }
                Ok(())
            })?;
        }
        Ok(attrs)
    }
}

/// The attributes of `#[block(...)]` or `#[field_group(...)]`.
#[derive(Default)]
pub(crate) struct TypeAttrs {
    pub(crate) handle: Option<LitStr>,
    pub(crate) icon: Option<LitStr>,
}

impl TypeAttrs {
    /// Reads `#[<name>(...)]`; `icon` is allowed only when `with_icon`.
    pub(crate) fn parse(
        attributes: &[Attribute],
        name: &str,
        with_icon: bool,
    ) -> syn::Result<TypeAttrs> {
        let mut attrs = TypeAttrs::default();
        for attribute in attributes.iter().filter(|a| a.path().is_ident(name)) {
            attribute.parse_nested_meta(|meta| {
                match key(&meta).as_str() {
                    "handle" => attrs.handle = Some(string(&meta)?),
                    "icon" if with_icon => attrs.icon = Some(string(&meta)?),
                    _ => return Err(unknown(&meta)),
                }
                Ok(())
            })?;
        }
        Ok(attrs)
    }
}

/// The value of `#[option(value = "...")]` on a variant.
pub(crate) fn option_value(attributes: &[Attribute]) -> syn::Result<Option<LitStr>> {
    let mut value = None;
    for attribute in attributes.iter().filter(|a| a.path().is_ident("option")) {
        attribute.parse_nested_meta(|meta| {
            match key(&meta).as_str() {
                "value" => value = Some(string(&meta)?),
                _ => return Err(unknown(&meta)),
            }
            Ok(())
        })?;
    }
    Ok(value)
}

/// The group of `#[picker(<group>)]` on a variant.
pub(crate) fn picker_member(attributes: &[Attribute]) -> syn::Result<Option<Ident>> {
    let mut group = None;
    for attribute in attributes.iter().filter(|a| a.path().is_ident("picker")) {
        attribute.parse_nested_meta(|meta| {
            let Some(ident) = meta.path.get_ident().cloned() else {
                return Err(meta.error("expected the identifier of a picker group"));
            };
            flag(&meta)?;
            group = Some(ident);
            Ok(())
        })?;
    }
    Ok(group)
}

/// A number of `min = ...` or `max = ...`: an integer or decimal literal, maybe negative.
pub(crate) struct Number {
    pub(crate) value: f64,
    /// The span of the literal.
    pub(crate) span: Span,
    /// The span of the key (`min` or `max`).
    pub(crate) key: Span,
    /// An integer literal, not a decimal one.
    pub(crate) integer: bool,
    pub(crate) negative: bool,
}

fn number(meta: &ParseNestedMeta<'_>) -> syn::Result<Number> {
    let key = meta.path.span();
    let input = meta.value()?;
    let negative: Option<Token![-]> = input.parse()?;
    let literal: Lit = input.parse()?;
    let span = literal.span();
    let (value, integer) = match &literal {
        Lit::Int(integer) => (integer.base10_parse::<f64>()?, true),
        Lit::Float(float) => (float.base10_parse::<f64>()?, false),
        _ => return Err(syn::Error::new(span, "expected a number")),
    };
    if !value.is_finite() {
        return Err(syn::Error::new(span, "expected a finite number"));
    }
    Ok(Number {
        value: if negative.is_some() { -value } else { value },
        span,
        key,
        integer,
        negative: negative.is_some() && value != 0.0,
    })
}

/// The attributes of a field: `#[field(...)]`, its labels, `#[indexed]` and `#[shared]`. A flag
/// is the span of its name; an option with a value keeps the span of its key.
#[derive(Default)]
pub(crate) struct FieldAttrs {
    pub(crate) required: Option<Span>,
    pub(crate) multiline: Option<Span>,
    pub(crate) monospace: Option<Span>,
    pub(crate) full: Option<Span>,
    pub(crate) table: Option<Span>,
    pub(crate) title: Option<Span>,
    pub(crate) min: Option<Number>,
    pub(crate) max: Option<Number>,
    pub(crate) default: Option<Keyed<Expr>>,
    pub(crate) tab: Option<Keyed<LitStr>>,
    pub(crate) width: Option<LitStr>,
    pub(crate) to: Option<Keyed<Vec<Path>>>,
    pub(crate) accept: Option<Keyed<Vec<Ident>>>,
    pub(crate) link_types: Option<Keyed<Vec<Ident>>>,
    pub(crate) allow: Option<Keyed<Vec<Ident>>>,
    pub(crate) deny: Option<Keyed<Vec<Ident>>>,
    pub(crate) headings: Option<Keyed<Vec<LitInt>>>,
    pub(crate) indexed: Option<Span>,
    pub(crate) shared: Option<Span>,
    /// `follows = true` or `follows = false`, with the span of the key.
    pub(crate) follows: Option<Keyed<bool>>,
    pub(crate) labels: Labels,
}

/// The paths inside `name(A, b::C)`, maybe none.
fn paths(meta: &ParseNestedMeta<'_>) -> syn::Result<Vec<Path>> {
    let content;
    syn::parenthesized!(content in meta.input);
    let paths = Punctuated::<Path, Token![,]>::parse_terminated(&content)?;
    Ok(paths.into_iter().collect())
}

/// The idents inside `name(a, b)`, maybe none.
fn idents(meta: &ParseNestedMeta<'_>) -> syn::Result<Vec<Ident>> {
    paths(meta)?
        .into_iter()
        .map(|path| match path.get_ident() {
            Some(ident) => Ok(ident.clone()),
            None => Err(syn::Error::new(path.span(), "expected an identifier")),
        })
        .collect()
}

/// `#[indexed]` or `#[shared]`: a bare name. Returns the span of the name.
fn marker(attribute: &Attribute, name: &str) -> syn::Result<Span> {
    match &attribute.meta {
        Meta::Path(path) => Ok(path.span()),
        Meta::List(_) => {
            attribute.parse_nested_meta(|meta| Err(unknown(&meta)))?;
            Ok(attribute.path().span())
        }
        Meta::NameValue(value) => Err(syn::Error::new(
            value.eq_token.span,
            message::takes_no_value(name),
        )),
    }
}

/// Adds the idents of another `allow(...)` or `deny(...)` to the earlier ones.
fn extend(slot: &mut Option<Keyed<Vec<Ident>>>, meta: &ParseNestedMeta<'_>) -> syn::Result<()> {
    let more = idents(meta)?;
    match slot {
        Some(existing) => existing.value.extend(more),
        None => *slot = Some(keyed(meta, more)),
    }
    Ok(())
}

impl FieldAttrs {
    pub(crate) fn parse(attributes: &[Attribute]) -> syn::Result<FieldAttrs> {
        let mut attrs = FieldAttrs {
            labels: Labels::parse(attributes)?,
            ..FieldAttrs::default()
        };
        for attribute in attributes {
            if attribute.path().is_ident("indexed") {
                attrs.indexed = Some(marker(attribute, "indexed")?);
            } else if attribute.path().is_ident("shared") {
                attrs.shared = Some(marker(attribute, "shared")?);
            } else if attribute.path().is_ident("field") {
                attribute.parse_nested_meta(|meta| attrs.option(&meta))?;
            }
        }
        Ok(attrs)
    }

    fn option(&mut self, meta: &ParseNestedMeta<'_>) -> syn::Result<()> {
        match key(meta).as_str() {
            "required" => self.required = Some(flag(meta)?),
            "multiline" => self.multiline = Some(flag(meta)?),
            "monospace" => self.monospace = Some(flag(meta)?),
            "full" => self.full = Some(flag(meta)?),
            "table" => self.table = Some(flag(meta)?),
            "title" => self.title = Some(flag(meta)?),
            "min" => self.min = Some(number(meta)?),
            "max" => self.max = Some(number(meta)?),
            "default" => {
                let key = meta.path.span();
                let value: Expr = meta.value()?.parse()?;
                self.default = Some(Keyed { key, value });
            }
            "tab" => self.tab = Some(keyed(meta, string(meta)?)),
            "width" => self.width = Some(string(meta)?),
            "follows" => self.follows = Some(keyed(meta, boolean(meta)?)),
            "to" => self.to = Some(keyed(meta, paths(meta)?)),
            "accept" => self.accept = Some(keyed(meta, idents(meta)?)),
            "link_types" => self.link_types = Some(keyed(meta, idents(meta)?)),
            "allow" => extend(&mut self.allow, meta)?,
            "deny" => extend(&mut self.deny, meta)?,
            "headings" => {
                let content;
                syn::parenthesized!(content in meta.input);
                let levels = Punctuated::<LitInt, Token![,]>::parse_terminated(&content)?;
                self.headings = Some(keyed(meta, levels.into_iter().collect()));
            }
            _ => return Err(unknown(meta)),
        }
        Ok(())
    }
}
