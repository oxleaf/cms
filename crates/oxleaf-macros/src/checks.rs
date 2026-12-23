//! The misuse rules of the derives.
//!
//! Rules the derive can decide from the tokens are `syn::Error`s at the offending tokens (they
//! become `compile_error!`). Rules that depend on a field's Rust type are decided by the compiler:
//! per field, the derive emits one constant that reads `<T as SealedFieldValue>::INFO` and panics
//! with the rule's message where the rule does not hold. The `panic!` carries the span of the
//! site's offending tokens, so the error points into the site's file and quotes no line of `oxleaf`
//! (see `oxleaf::schema::field_value`).
//!
//! A field whose type is not a field type fails on the `SealedFieldValue` bound of the `<T as
//! SealedFieldValue>::…` paths. Every such path is spanned at the field's type, so the compiler
//! reports the error once, at that type.
//!
//! The compile-fail snapshots hold the output of these rules, and a change to the derives keeps
//! that output:
//!
//! - generated code that names a field's type does so through [`FieldType::sealed`] or
//!   [`FieldType::call`], never through `quote!(#ty …)` or a helper with a `T: FieldValue` bound,
//!   which would add a second error to an unknown field type or quote a line of `oxleaf`;
//! - each field's rules stay in one top-level `const _: () = { … };` (the compiler names it `_`
//!   in the error), in the order of [`type_rules`];
//! - the texts stay those of `message.rs`.

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::{Ident, Path, Type};

use crate::attr::{FieldAttrs, Number};
use crate::message;

/// The features that `allow(...)` and `deny(...)` name.
pub(crate) const FEATURES: [&str; 15] = [
    "bold",
    "italic",
    "link",
    "heading",
    "bullet_list",
    "ordered_list",
    "blockquote",
    "hard_break",
    "underline",
    "strike",
    "code",
    "code_block",
    "horizontal_rule",
    "image",
    "embed",
];

/// The derive a field belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Container {
    ContentType,
    Block,
    FieldGroup,
}

/// What the title rules say about a field of a content type.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TitleRole {
    /// Not the title field.
    None,
    /// The field that carries `#[field(title)]`.
    Marked,
    /// The field named `title` while no field carries `#[field(title)]`.
    Named,
}

/// `^[a-z][a-z0-9_]*$`, at most 64 characters.
pub(crate) fn is_field_handle(handle: &str) -> bool {
    let mut bytes = handle.bytes();
    handle.len() <= 64
        && bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// `^[a-z][a-z0-9]*(-[a-z0-9]+)*$`, at most 64 characters.
pub(crate) fn is_type_handle(handle: &str) -> bool {
    handle.len() <= 64
        && handle
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_lowercase())
        && handle.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// A path literal: starts with `/`, no empty segment, no trailing `/` unless it is `/`, no
/// whitespace, `?` or `#`.
pub(crate) fn is_path_literal(path: &str) -> bool {
    if path == "/" {
        return true;
    }
    path.starts_with('/')
        && !path.ends_with('/')
        && !path.contains("//")
        && !path
            .chars()
            .any(|character| character.is_whitespace() || character == '?' || character == '#')
}

/// The error of a handle that is not a type handle.
pub(crate) fn check_type_handle(handle: &str, span: Span) -> syn::Result<()> {
    if is_type_handle(handle) {
        Ok(())
    } else {
        Err(syn::Error::new(span, message::type_handle(handle)))
    }
}

/// The tokens of a type with every `Self` replaced by the struct's name, for code outside the
/// struct's impls.
pub(crate) fn without_self(tokens: TokenStream, name: &Ident) -> TokenStream {
    tokens
        .into_iter()
        .map(|tree| match tree {
            TokenTree::Ident(ident) if ident == "Self" => {
                let mut replaced = name.clone();
                replaced.set_span(ident.span());
                TokenTree::Ident(replaced)
            }
            TokenTree::Group(group) => {
                let mut replaced =
                    proc_macro2::Group::new(group.delimiter(), without_self(group.stream(), name));
                replaced.set_span(group.span());
                TokenTree::Group(replaced)
            }
            other => other,
        })
        .collect()
}

/// The first and the last span of a token stream; a group gives its opening and closing
/// delimiter.
fn outer_spans(tokens: &TokenStream) -> (Span, Span) {
    let mut trees = tokens.clone().into_iter();
    let first = trees.next();
    let last = trees.last().or_else(|| first.clone());
    let open = match &first {
        Some(TokenTree::Group(group)) => group.span_open(),
        Some(tree) => tree.span(),
        None => Span::call_site(),
    };
    let close = match &last {
        Some(TokenTree::Group(group)) => group.span_close(),
        Some(tree) => tree.span(),
        None => Span::call_site(),
    };
    (open, close)
}

/// A field's Rust type as the generated code names it.
pub(crate) struct FieldType {
    /// The type, with `Self` replaced by the struct's name.
    tokens: TokenStream,
    first: Span,
    last: Span,
}

impl FieldType {
    pub(crate) fn new(ty: &Type, name: &Ident) -> FieldType {
        let tokens = without_self(ty.to_token_stream(), name);
        let (first, last) = outer_spans(&tokens);
        FieldType {
            tokens,
            first,
            last,
        }
    }

    /// `<T as ::oxleaf::__private::SealedFieldValue>::<item>`, spanned so that it covers exactly
    /// the field's type: an error about the path points at that type, and identical errors of
    /// several such paths collapse into one.
    pub(crate) fn sealed(&self, item: &str) -> TokenStream {
        let tokens = &self.tokens;
        let item = Ident::new(item, self.last);
        let open = quote_spanned!(self.first=> <);
        let close = quote_spanned!(self.last=> as ::oxleaf::__private::SealedFieldValue>::#item);
        quote!(#open #tokens #close)
    }

    /// `<T as ::oxleaf::__private::SealedFieldValue>::<item>(<arguments>)`, with the parentheses
    /// spanned at the type too, so that an error about the call points at the type as well.
    pub(crate) fn call(&self, item: &str, arguments: TokenStream) -> TokenStream {
        let path = self.sealed(item);
        let mut arguments = proc_macro2::Group::new(proc_macro2::Delimiter::Parenthesis, arguments);
        arguments.set_span(self.last);
        quote!(#path #arguments)
    }

    /// The spans of the type's first and last token.
    pub(crate) fn outer(&self) -> (Span, Span) {
        (self.first, self.last)
    }

    /// The spans of the type's first and last token, as where an error points.
    pub(crate) fn spans(&self) -> Spans {
        Spans(self.first, self.last)
    }

    /// `let <name>: &<T as SealedFieldValue>::DefaultArg = <value>;`, with every token but the
    /// value spanned at the type: the compiler checks the type of a local at the statement.
    pub(crate) fn default_binding(&self, name: &Ident, value: TokenStream) -> TokenStream {
        let argument = self.sealed("DefaultArg");
        let open = quote_spanned!(self.first=> let #name: &);
        let assign = quote_spanned!(self.last=> =);
        let end = quote_spanned!(self.last=> ;);
        quote!(#open #argument #assign #value #end)
    }
}

/// Where an error points: from the first span to the last.
#[derive(Clone, Copy)]
pub(crate) struct Spans(Span, Span);

impl From<Span> for Spans {
    fn from(span: Span) -> Spans {
        Spans(span, span)
    }
}

/// `::core::panic!(<message>)`, spanned so that the macro call covers the offending tokens.
fn fail(spans: Spans, text: &str) -> TokenStream {
    debug_assert!(
        !text.contains(['{', '}']),
        "a panic literal holds no braces"
    );
    let Spans(first, last) = spans;
    let mut arguments = proc_macro2::Group::new(proc_macro2::Delimiter::Parenthesis, quote!(#text));
    arguments.set_span(last);
    quote_spanned!(first=> ::core::panic! #arguments)
}

/// One rule: `if <violated> { panic!(<message>) }`.
fn rule(violated: TokenStream, spans: impl Into<Spans>, text: &str) -> TokenStream {
    let fail = fail(spans.into(), text);
    quote!(if #violated { #fail })
}

/// The name of the generated option for the `allows` check.
fn option_rule(option: &str, variant: &str, span: Span) -> TokenStream {
    let variant = Ident::new(variant, Span::call_site());
    rule(
        quote!(!::oxleaf::__private::allows(field, ::oxleaf::__private::FieldOption::#variant)),
        span,
        &message::not_allowed(option),
    )
}

/// The rules on how a `min` or `max` literal fits the field type.
fn bound_rules(option: &str, number: &Number) -> Vec<TokenStream> {
    let mut rules = Vec::new();
    if !number.integer {
        rules.push(rule(
            quote!(!::oxleaf::__private::is_decimal(field)),
            number.span,
            &message::decimal_bound(option),
        ));
    }
    if number.negative {
        rules.push(rule(
            quote!(!::oxleaf::__private::is_number(field)),
            number.span,
            &message::negative_bound(option),
        ));
    }
    rules
}

/// The constant that checks the type-dependent rules of one field, or nothing when no rule applies.
pub(crate) fn type_rules(
    ty: &FieldType,
    attrs: &FieldAttrs,
    container: Container,
    title: TitleRole,
) -> TokenStream {
    let mut rules = Vec::new();

    let keyed = if container == Container::Block {
        quote!(::oxleaf::__private::keyed_in_block(field))
    } else {
        quote!(::oxleaf::__private::keyed_list(field))
    };
    rules.push(rule(keyed, ty.spans(), message::KEYED_GROUP));

    if let Some(span) = attrs.shared {
        rules.push(rule(
            quote!(!::oxleaf::__private::shareable(field)),
            span,
            message::NOT_SHAREABLE,
        ));
    }
    if let Some(span) = attrs.indexed {
        rules.push(rule(
            quote!(!::oxleaf::__private::indexable(field)),
            span,
            message::NOT_INDEXABLE,
        ));
    }

    if let Some(span) = attrs.required {
        rules.push(option_rule("required", "Required", span));
    }
    if let Some(default) = &attrs.default {
        rules.push(option_rule("default", "Default", default.key));
    }
    if let Some(min) = &attrs.min {
        rules.push(option_rule("min", "Min", min.key));
        rules.extend(bound_rules("min", min));
    }
    if let Some(max) = &attrs.max {
        rules.push(option_rule("max", "Max", max.key));
        rules.extend(bound_rules("max", max));
    }
    if let Some(span) = attrs.multiline {
        rules.push(option_rule("multiline", "Multiline", span));
    }
    if let Some(accept) = &attrs.accept {
        rules.push(option_rule("accept", "Accept", accept.key));
    }
    if let Some(link_types) = &attrs.link_types {
        rules.push(option_rule("link_types", "LinkTypes", link_types.key));
    }
    if let Some(allow) = &attrs.allow {
        rules.push(option_rule("allow", "Allow", allow.key));
    }
    if let Some(deny) = &attrs.deny {
        rules.push(option_rule("deny", "Deny", deny.key));
    }
    if let Some(headings) = &attrs.headings {
        rules.push(option_rule("headings", "Headings", headings.key));
    }

    if let Some(span) = attrs.full {
        rules.push(rule(
            quote!(!::oxleaf::__private::is_relation(field)),
            span,
            &message::not_allowed("full"),
        ));
    }

    if let Some(span) = attrs.table {
        rules.push(rule(
            quote!(!::oxleaf::__private::is_list(field)),
            span,
            &message::not_allowed("table"),
        ));
        rules.push(rule(quote!(!field.item_cells), span, message::TABLE_CELLS));
    }

    match &attrs.to {
        Some(to) => {
            rules.push(rule(
                quote!(!::oxleaf::__private::is_relation(field)),
                to.key,
                &message::not_allowed("to"),
            ));
            rules.push(rule(
                quote!(::oxleaf::__private::typed_relation(field)),
                to.key,
                message::TO_ON_UNTYPED_REL_ONLY,
            ));
            if to.value.is_empty() {
                rules.push(rule(
                    quote!(::oxleaf::__private::untyped_relation(field)),
                    to.key,
                    message::NEEDS_TO,
                ));
            }
        }
        None => rules.push(rule(
            quote!(::oxleaf::__private::untyped_relation(field)),
            ty.spans(),
            message::NEEDS_TO,
        )),
    }

    if attrs.default.is_none() {
        rules.push(rule(
            quote!(::oxleaf::__private::needs_default(field)),
            ty.spans(),
            message::NEEDS_DEFAULT,
        ));
    }

    // Only the text type is checked here; its single line is checked from the tokens...
    match (title, attrs.title) {
        (TitleRole::Marked, Some(span)) => rules.push(rule(
            quote!(!::oxleaf::__private::is_text(field)),
            span,
            message::TITLE_TYPE,
        )),
        (TitleRole::Named, _) => rules.push(rule(
            quote!(!::oxleaf::__private::is_text(field)),
            ty.spans(),
            message::NAMED_TITLE,
        )),
        _ => {}
    }

    let info = ty.sealed("INFO");
    quote! {
        const _: () = {
            let field = #info;
            #(#rules)*
        };
    }
}

/// The constant that checks that a non-routable content type names no routable child type, so
/// every ancestor of a routable leaf is routable. A routable content type may name children of
/// either kind, and `Self` needs no check.
pub(crate) fn child_rule(parent: &Ident, child: &Path, parent_routable: bool) -> TokenStream {
    if parent_routable || child.is_ident("Self") {
        return TokenStream::new();
    }
    let (first, last) = outer_spans(&child.to_token_stream());
    let written = child.to_token_stream().to_string().replace(' ', "");
    let text = message::routable_child(&parent.to_string(), &written);
    let violated = quote!(<#child as ::oxleaf::schema::ContentType>::ROUTABLE);
    let rule = rule(violated, Spans(first, last), &text);
    quote! {
        const _: () = {
            #rule
        };
    }
}

/// The rules of one field that the tokens decide: `headings`, the rich text features, `multiline`
/// on the title field and the keyed fields of a block.
pub(crate) fn token_rules(
    handle: &str,
    attrs: &FieldAttrs,
    container: Container,
    title: TitleRole,
) -> syn::Result<()> {
    if container != Container::ContentType {
        if let Some(span) = attrs.title {
            return Err(syn::Error::new(
                span,
                message::content_type_field_only("title"),
            ));
        }
        if let Some(tab) = &attrs.tab {
            return Err(syn::Error::new(
                tab.key,
                message::content_type_field_only("tab"),
            ));
        }
    }
    if let (Some(_), Some(follows)) = (attrs.shared, &attrs.follows) {
        return Err(syn::Error::new(follows.key, message::FOLLOWS_ON_SHARED));
    }
    if container == Container::Block {
        if let Some(span) = attrs.shared {
            return Err(syn::Error::new(span, message::keyed_in_block("shared")));
        }
        if let Some(span) = attrs.indexed {
            return Err(syn::Error::new(span, message::keyed_in_block("indexed")));
        }
    }
    if !is_field_handle(handle) {
        // Reported by the caller at the field's name; nothing more to check here.
        return Ok(());
    }
    if let Some(span) = attrs.monospace
        && attrs.multiline.is_none()
    {
        return Err(syn::Error::new(span, message::MONOSPACE));
    }
    if let Some(span) = attrs.multiline {
        match title {
            TitleRole::Marked => return Err(syn::Error::new(span, message::TITLE_TYPE)),
            TitleRole::Named => return Err(syn::Error::new(span, message::NAMED_TITLE)),
            TitleRole::None => {}
        }
    }
    if let (Some(min), Some(max)) = (&attrs.min, &attrs.max)
        && min.value > max.value
    {
        return Err(syn::Error::new(min.span, message::MIN_ABOVE_MAX));
    }
    let allow = attrs.allow.as_ref().map_or(&[][..], |keyed| &keyed.value);
    let deny = attrs.deny.as_ref().map_or(&[][..], |keyed| &keyed.value);
    for feature in allow.iter().chain(deny) {
        if !FEATURES.contains(&feature.to_string().as_str()) {
            return Err(syn::Error::new(
                feature.span(),
                message::unknown_option(&feature.to_string()),
            ));
        }
    }
    if let Some(feature) = deny.iter().find(|feature| allow.contains(feature)) {
        return Err(syn::Error::new(
            feature.span(),
            message::feature_in_both(&feature.to_string()),
        ));
    }
    if let Some(headings) = &attrs.headings {
        if deny.iter().any(|feature| feature == "heading") {
            return Err(syn::Error::new(
                headings.key,
                message::not_allowed("headings"),
            ));
        }
        if headings.value.is_empty() {
            return Err(syn::Error::new(headings.key, message::HEADING_LEVELS));
        }
        for level in &headings.value {
            if !matches!(level.base10_parse::<u8>(), Ok(1..=6)) {
                return Err(syn::Error::new(level.span(), message::HEADING_LEVELS));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_handles_follow_the_pattern() {
        for handle in ["title", "a", "starts_at", "h2", "a_"] {
            assert!(is_field_handle(handle), "{handle}");
        }
        for handle in ["_hidden", "Title", "2nd", "", "a-b", "é"] {
            assert!(!is_field_handle(handle), "{handle}");
        }
        assert!(is_field_handle(&"a".repeat(64)));
        assert!(!is_field_handle(&"a".repeat(65)));
    }

    #[test]
    fn type_handles_follow_the_pattern() {
        for handle in ["article", "menu-item", "h2-block", "a1-b2"] {
            assert!(is_type_handle(handle), "{handle}");
        }
        for handle in [
            "Blog_Post",
            "blog_post",
            "-a",
            "a-",
            "a--b",
            "1a",
            "",
            "café",
        ] {
            assert!(!is_type_handle(handle), "{handle}");
        }
        assert!(!is_type_handle(&"a".repeat(65)));
    }

    #[test]
    fn path_literals_follow_section_3_5() {
        for path in ["/", "/news", "/a/b"] {
            assert!(is_path_literal(path), "{path}");
        }
        for path in ["home", "", "/a/", "//", "/a//b", "/a b", "/a?b", "/a#b"] {
            assert!(!is_path_literal(path), "{path}");
        }
    }
}
