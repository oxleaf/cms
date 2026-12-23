//! The code the five derives generate. Every path in it starts with `::oxleaf::`, which works in a
//! site's crate and, through `extern crate self as oxleaf;`, inside `crates/oxleaf` itself.
//!
//! The generated items of one derive live in one `const _: () = { … };` block, so two derives on
//! one struct (`ContentType` and `Block`) never clash.

use std::collections::HashSet;

use proc_macro2::{Literal, Span, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{Attribute, Data, DeriveInput, Expr, Fields, Ident, LitStr, Type};

use crate::attr::{
    ContentTypeAttrs, FieldAttrs, Labels, Number, Pairs, TypeAttrs, named_list, option_value,
    picker_member,
};
use crate::case::{identifier_handle, kebab_case};
use crate::checks::{
    self, Container, FieldType, TitleRole, check_type_handle, is_field_handle, is_path_literal,
};
use crate::message;

/// One field of a struct with named fields.
struct Field<'a> {
    member: &'a Ident,
    handle: String,
    /// The type as the code outside the struct's impls names it.
    field_type: FieldType,
    attrs: FieldAttrs,
}

/// The named fields of a struct without generics, each with a valid field handle.
fn named_fields<'a>(input: &'a DeriveInput, derive: &str) -> syn::Result<Vec<Field<'a>>> {
    let message = message::struct_only(derive);
    if !input.generics.params.is_empty() || input.generics.where_clause.is_some() {
        return Err(syn::Error::new(input.generics.span(), message));
    }
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(input.ident.span(), message));
    };
    let Fields::Named(named) = &data.fields else {
        return Err(syn::Error::new(input.ident.span(), message));
    };
    named
        .named
        .iter()
        .map(|field| {
            let member = field
                .ident
                .as_ref()
                .ok_or_else(|| syn::Error::new(field.span(), message.clone()))?;
            let handle = member.unraw().to_string();
            if !is_field_handle(&handle) {
                return Err(syn::Error::new(
                    member.span(),
                    message::field_handle(&handle),
                ));
            }
            Ok(Field {
                member,
                handle,
                field_type: FieldType::new(&field.ty, &input.ident),
                attrs: FieldAttrs::parse(&field.attrs)?,
            })
        })
        .collect()
}

/// `#[tabs]` on a block or a field group.
fn no_tabs(attributes: &[Attribute]) -> syn::Result<()> {
    match attributes.iter().find(|a| a.path().is_ident("tabs")) {
        Some(attribute) => Err(syn::Error::new(
            attribute.path().span(),
            message::TABS_ON_CONTENT_TYPE_ONLY,
        )),
        None => Ok(()),
    }
}

/// `&[("en", "Title"), ("nl", "Titel")]`.
fn pairs(pairs: &[(String, String)]) -> TokenStream {
    let items = pairs
        .iter()
        .map(|(language, text)| quote!((#language, #text)));
    quote!(&[#(#items),*])
}

/// `Some::<&[(&str, &str)]>(&[...])` or `None`.
fn optional_pairs(value: Option<&Pairs>) -> TokenStream {
    match value {
        Some(value) => {
            let value = pairs(value);
            quote!(::core::option::Option::Some::<&[(&str, &str)]>(#value))
        }
        None => quote!(::core::option::Option::None),
    }
}

fn optional_string(value: Option<&str>) -> TokenStream {
    match value {
        Some(value) => quote!(::core::option::Option::Some(#value)),
        None => quote!(::core::option::Option::None),
    }
}

fn optional_owned(value: Option<&str>) -> TokenStream {
    match value {
        Some(value) => quote!(::core::option::Option::Some(::std::string::String::from(#value))),
        None => quote!(::core::option::Option::None),
    }
}

/// `Some(1f64)`, `Some(-0.5f64)` or `None`.
fn optional_number(number: Option<&Number>) -> TokenStream {
    match number {
        Some(number) => {
            let literal = Literal::f64_suffixed(number.value.abs());
            let sign = (number.value < 0.0).then(|| quote_spanned!(number.span=> -));
            quote_spanned!(number.span=> ::core::option::Option::Some(#sign #literal))
        }
        None => quote!(::core::option::Option::None),
    }
}

/// The name of the generated function that returns a field's declared default.
fn default_function(field: &Field<'_>) -> Ident {
    format_ident!("__oxleaf_default_{}", field.handle)
}

/// An expression that `&` can borrow without parentheses.
fn binds_tighter_than_borrow(expression: &Expr) -> bool {
    matches!(
        expression,
        Expr::Lit(_)
            | Expr::Path(_)
            | Expr::Array(_)
            | Expr::Call(_)
            | Expr::MethodCall(_)
            | Expr::Field(_)
            | Expr::Index(_)
            | Expr::Struct(_)
            | Expr::Tuple(_)
            | Expr::Paren(_)
            | Expr::Macro(_)
            | Expr::Unary(_)
    )
}

/// `&<expr>`, spanned at the expression so a type error points there.
fn borrowed(expression: &Expr) -> TokenStream {
    let tokens = expression.to_token_stream();
    let first = tokens
        .clone()
        .into_iter()
        .next()
        .map_or_else(Span::call_site, |tree| match tree {
            TokenTree::Group(group) => group.span_open(),
            other => other.span(),
        });
    if binds_tighter_than_borrow(expression) {
        quote_spanned!(first=> &#tokens)
    } else {
        let mut group = proc_macro2::Group::new(proc_macro2::Delimiter::Parenthesis, tokens);
        group.set_span(first);
        quote_spanned!(first=> &#group)
    }
}

/// The functions that return the declared defaults, in the stored shape. The default expression is
/// bound to a `&<T as SealedFieldValue>::DefaultArg`, so a value of the wrong type is the
/// compiler's own `mismatched types` at the site's expression, and nothing in it quotes `oxleaf`.
fn default_functions(fields: &[Field<'_>]) -> TokenStream {
    let functions = fields.iter().filter_map(|field| {
        let default = field.attrs.default.as_ref()?;
        let name = default_function(field);
        let value = Ident::new("value", field.field_type.outer().0);
        let binding = field
            .field_type
            .default_binding(&value, borrowed(&default.value));
        let convert = field.field_type.call("__default", quote!(#value));
        let (first, last) = field.field_type.outer();
        let header = quote_spanned!(first=> fn #name() -> ::oxleaf::__private::JsonValue);
        let mut body =
            proc_macro2::Group::new(proc_macro2::Delimiter::Brace, quote!(#binding #convert));
        body.set_span(last);
        Some(quote! {
            #[allow(unused_parens, clippy::needless_borrow)]
            #header #body
        })
    });
    quote!(#(#functions)*)
}

fn width(value: Option<&LitStr>) -> syn::Result<TokenStream> {
    match value.map(LitStr::value).as_deref() {
        None | Some("full") => Ok(quote!(::oxleaf::schema::Width::Full)),
        Some("half") => Ok(quote!(::oxleaf::schema::Width::Half)),
        Some(_) => Err(syn::Error::new(
            value.map_or_else(Span::call_site, LitStr::span),
            message::WIDTH,
        )),
    }
}

fn unknown_value(ident: &Ident) -> syn::Error {
    syn::Error::new(ident.span(), message::unknown_option(&ident.to_string()))
}

fn asset_kinds(idents: &[Ident]) -> syn::Result<TokenStream> {
    let kinds = idents
        .iter()
        .map(|ident| {
            let variant = match ident.to_string().as_str() {
                "image" => quote!(Image),
                "document" => quote!(Document),
                "video" => quote!(Video),
                "other" => quote!(Other),
                _ => return Err(unknown_value(ident)),
            };
            Ok(quote!(::oxleaf::schema::AssetKind::#variant))
        })
        .collect::<syn::Result<Vec<_>>>()?;
    Ok(quote!(&[#(#kinds),*]))
}

fn link_types(idents: Option<&Vec<Ident>>) -> syn::Result<TokenStream> {
    let Some(idents) = idents else {
        return Ok(quote!(::core::option::Option::None));
    };
    let types = idents
        .iter()
        .map(|ident| {
            let variant = match ident.to_string().as_str() {
                "page" => quote!(Page),
                "url" => quote!(Url),
                "email" => quote!(Email),
                "phone" => quote!(Phone),
                "asset" => quote!(Asset),
                _ => return Err(unknown_value(ident)),
            };
            Ok(quote!(::oxleaf::schema::LinkType::#variant))
        })
        .collect::<syn::Result<Vec<_>>>()?;
    Ok(quote!(::core::option::Option::Some::<&[::oxleaf::schema::LinkType]>(&[#(#types),*])))
}

/// The names of `allow(...)` or `deny(...)`; [`checks::token_rules`] has checked them.
fn features(idents: Option<&Vec<Ident>>) -> TokenStream {
    let names = idents.into_iter().flatten().map(ToString::to_string);
    quote!(&[#(#names),*])
}

fn headings(levels: Option<&Vec<syn::LitInt>>) -> syn::Result<TokenStream> {
    let Some(levels) = levels else {
        return Ok(quote!(::core::option::Option::None));
    };
    let levels = levels
        .iter()
        .map(|level| level.base10_parse::<u8>())
        .collect::<syn::Result<Vec<u8>>>()?;
    Ok(quote!(::core::option::Option::Some::<&[u8]>(&[#(#levels),*])))
}

/// The definition of one declared field, built with `builder` at hand. `follows` is the default of
/// the field's container: a content type's `follows`, else `true`. A shared field always follows:
/// it is not part of following.
fn field_def(field: &Field<'_>, tab: Option<&str>, follows: bool) -> syn::Result<TokenStream> {
    let handle = &field.handle;
    let attrs = &field.attrs;
    let label = optional_pairs(attrs.labels.label.as_ref());
    let help = optional_pairs(attrs.labels.help.as_ref());
    let required = attrs.required.is_some();
    let shared = attrs.shared.is_some();
    let indexed = attrs.indexed.is_some();
    let follows = shared || attrs.follows.as_ref().map_or(follows, |keyed| keyed.value);
    let tab = optional_string(tab);
    let width = width(attrs.width.as_ref())?;
    let default = if attrs.default.is_some() {
        let function = default_function(field);
        quote!(::core::option::Option::Some(#function()))
    } else {
        quote!(::core::option::Option::None)
    };
    let field_attrs = field_attrs(attrs)?;
    let describe = field.field_type.sealed("__describe");
    Ok(quote! {
        ::oxleaf::__private::field(builder, ::oxleaf::__private::FieldSpec {
            handle: #handle,
            label: ::oxleaf::__private::field_label(#handle, #label),
            help: ::oxleaf::__private::help(#help),
            required: #required,
            shared: #shared,
            indexed: #indexed,
            follows: #follows,
            tab: #tab,
            width: #width,
            default: #default,
            attrs: #field_attrs,
        }, #describe)
    })
}

/// The `#[field(...)]` options of a field as the `FieldAttrs` its type reads, both to describe
/// itself and to read its stored value (a rich text field's profile).
fn field_attrs(attrs: &FieldAttrs) -> syn::Result<TokenStream> {
    let multiline = attrs.multiline.is_some();
    let monospace = attrs.monospace.is_some();
    let full = attrs.full.is_some();
    let table = attrs.table.is_some();
    let min = optional_number(attrs.min.as_ref());
    let max = optional_number(attrs.max.as_ref());
    let to = attrs.to.iter().flat_map(|to| &to.value);
    let accept = asset_kinds(attrs.accept.as_ref().map_or(&[][..], |keyed| &keyed.value))?;
    let link_types = link_types(attrs.link_types.as_ref().map(|keyed| &keyed.value))?;
    let allow = features(attrs.allow.as_ref().map(|keyed| &keyed.value));
    let deny = features(attrs.deny.as_ref().map(|keyed| &keyed.value));
    let headings = headings(attrs.headings.as_ref().map(|keyed| &keyed.value))?;
    Ok(quote! {
        ::oxleaf::__private::FieldAttrs {
            multiline: #multiline,
            monospace: #monospace,
            full: #full,
            table: #table,
            min: #min,
            max: #max,
            to: &[#(<#to as ::oxleaf::schema::ContentType>::HANDLE),*],
            accept: #accept,
            link_types: #link_types,
            allow: #allow,
            deny: #deny,
            headings: #headings,
        }
    })
}

/// `from_fields`: each declared field read from the stored object, with its options (the read
/// form of a rich text field depends on its profile).
fn from_fields(fields: &[Field<'_>]) -> syn::Result<TokenStream> {
    let members = fields
        .iter()
        .map(|field| {
            let member = field.member;
            let handle = &field.handle;
            let default = if field.attrs.default.is_some() {
                let function = default_function(field);
                quote!(::core::option::Option::Some(#function()))
            } else {
                quote!(::core::option::Option::None)
            };
            let attrs = field_attrs(&field.attrs)?;
            let read = field.field_type.sealed("__read_field");
            let zero = field.field_type.sealed("__zero");
            Ok(quote!(
                #member: ::oxleaf::__private::read(fields, #handle, #default, &#attrs, #read, #zero)
            ))
        })
        .collect::<syn::Result<Vec<_>>>()?;
    Ok(quote! {
        fn from_fields(fields: &::oxleaf::schema::Fields) -> Self {
            Self { #(#members),* }
        }
    })
}

/// `to_fields`: each declared field in its stored shape.
fn to_fields(fields: &[Field<'_>]) -> TokenStream {
    let writes = fields.iter().map(|field| {
        let member = field.member;
        let handle = &field.handle;
        let write = field.field_type.call("__write", quote!(&self.#member));
        quote!(::oxleaf::__private::write(&mut fields, #handle, #write);)
    });
    quote! {
        fn to_fields(&self) -> ::oxleaf::schema::Fields {
            let mut fields = ::oxleaf::schema::Fields::new();
            #(#writes)*
            fields
        }
    }
}

/// A container's handle: `handle = "..."` or the kebab-case of its name; an error when it is not a
/// type handle.
fn type_handle(explicit: Option<&LitStr>, name: &Ident) -> syn::Result<String> {
    let (handle, span) = explicit.map_or_else(
        || (kebab_case(&name.unraw().to_string()), name.span()),
        |explicit| (explicit.value(), explicit.span()),
    );
    check_type_handle(&handle, span)?;
    Ok(handle)
}

/// The handles of the tabs or picker groups of a container, each once.
fn named_handles(items: &[crate::attr::Named], what: &str) -> syn::Result<Vec<String>> {
    let mut handles: Vec<String> = Vec::new();
    for item in items {
        let handle = identifier_handle(&item.ident.to_string());
        check_type_handle(&handle, item.ident.span())?;
        if handles.contains(&handle) {
            return Err(syn::Error::new(
                item.ident.span(),
                message::duplicate(what, &handle),
            ));
        }
        handles.push(handle);
    }
    Ok(handles)
}

/// The constants of the type-dependent rules of every field.
fn type_rules(
    fields: &[Field<'_>],
    container: Container,
    title: impl Fn(&Field<'_>) -> TitleRole,
) -> TokenStream {
    let rules = fields
        .iter()
        .map(|field| checks::type_rules(&field.field_type, &field.attrs, container, title(field)));
    quote!(#(#rules)*)
}

fn type_label(handle: &str, labels: &Labels) -> TokenStream {
    let declared = pairs(labels.label.as_deref().unwrap_or_default());
    quote!(::oxleaf::__private::label(#handle, #declared))
}

fn type_plural(labels: &Labels) -> TokenStream {
    let declared = pairs(labels.label_plural.as_deref().unwrap_or_default());
    quote!(::oxleaf::__private::plural(&label, #declared))
}

/// `#[derive(ContentType)]`.
pub(crate) fn content_type(input: &DeriveInput) -> syn::Result<TokenStream> {
    let fields = named_fields(input, "ContentType")?;
    let attrs = ContentTypeAttrs::parse(&input.attrs)?;
    let labels = Labels::parse(&input.attrs)?;
    let mut tabs = Vec::new();
    for attribute in input.attrs.iter().filter(|a| a.path().is_ident("tabs")) {
        tabs.extend(named_list(attribute)?);
    }

    let name = &input.ident;
    let handle = type_handle(attrs.handle.as_ref(), name)?;
    let routable = !attrs.non_routable;
    if routable {
        if let Some(preview) = &attrs.preview {
            return Err(syn::Error::new(
                preview.key,
                message::PREVIEW_ON_NON_ROUTABLE_ONLY,
            ));
        }
    } else {
        if let Some(page) = &attrs.page {
            return Err(syn::Error::new(page.key, message::PAGE_ON_ROUTABLE_ONLY));
        }
        if let Some(preview) = &attrs.preview
            && !is_path_literal(&preview.value.value())
        {
            return Err(syn::Error::new(preview.value.span(), message::PREVIEW_PATH));
        }
    }
    let tab_handles = named_handles(&tabs, "tab")?;

    let marked: Vec<&Field<'_>> = fields
        .iter()
        .filter(|field| field.attrs.title.is_some())
        .collect();
    if let [first, second, ..] = marked.as_slice()
        && let Some(span) = second.attrs.title
    {
        return Err(syn::Error::new(span, message::second_title(&first.handle)));
    }
    let role = |field: &Field<'_>| {
        if field.attrs.title.is_some() {
            TitleRole::Marked
        } else if marked.is_empty() && field.handle == "title" {
            TitleRole::Named
        } else {
            TitleRole::None
        }
    };
    for field in &fields {
        checks::token_rules(
            &field.handle,
            &field.attrs,
            Container::ContentType,
            role(field),
        )?;
        if let Some(tab) = &field.attrs.tab
            && !tab_handles.contains(&tab.value.value())
        {
            return Err(syn::Error::new(
                tab.value.span(),
                message::unknown_tab(&tab.value.value(), !tab_handles.is_empty()),
            ));
        }
    }

    let label = type_label(&handle, &labels);
    let label_plural = type_plural(&labels);
    let icon = optional_owned(attrs.icon.as_ref().map(LitStr::value).as_deref());
    let children = &attrs.children;

    let title_field = marked
        .first()
        .copied()
        .or_else(|| fields.iter().find(|field| field.handle == "title"));
    let title = title_field.map_or("title", |field| field.handle.as_str());
    let page = if routable {
        let page = attrs
            .page
            .as_ref()
            .map_or_else(|| name.unraw().to_string(), |page| page.value.value());
        quote!(::core::option::Option::Some(::std::string::String::from(#page)))
    } else {
        quote!(::core::option::Option::None)
    };
    let preview = match (&attrs.preview, routable) {
        (_, true) => quote!(::oxleaf::schema::PreviewTarget::Own),
        (Some(path), false) => {
            let path = &path.value;
            quote!(::oxleaf::schema::PreviewTarget::Path(::std::string::String::from(#path)))
        }
        (None, false) => quote!(::oxleaf::schema::PreviewTarget::None),
    };

    let tab_defs = tabs.iter().zip(&tab_handles).map(|(tab, handle)| {
        let declared = pairs(&tab.pairs);
        quote!(::oxleaf::__private::tab(#handle, #declared))
    });
    let first_tab = tab_handles.first().map(String::as_str);
    let type_follows = attrs.follows.unwrap_or(true);
    let implicit_title = if title_field.is_none() {
        let tab = optional_string(first_tab);
        quote!(::oxleaf::__private::implicit_title(#tab, #type_follows),)
    } else {
        quote!()
    };
    let field_defs = fields
        .iter()
        .map(|field| {
            let tab = match &field.attrs.tab {
                Some(tab) => Some(tab.value.value()),
                None => first_tab.map(str::to_owned),
            };
            field_def(field, tab.as_deref(), type_follows)
        })
        .collect::<syn::Result<Vec<_>>>()?;

    let defaults = default_functions(&fields);
    let from_fields = from_fields(&fields)?;
    let to_fields = to_fields(&fields);
    let field_rules = type_rules(&fields, Container::ContentType, role);
    let child_rules = children
        .iter()
        .map(|child| checks::child_rule(name, child, routable));
    Ok(quote! {
        const _: () = {
            #defaults

            #[automatically_derived]
            impl ::oxleaf::schema::ContentType for #name {
                const HANDLE: &'static str = #handle;
                const ROUTABLE: bool = #routable;

                fn describe(builder: &mut ::oxleaf::schema::SchemaBuilder) {
                    let type_id = ::oxleaf::__private::TypeId::of::<Self>();
                    let label = #label;
                    if !builder.__enter_content_type(type_id, #handle, &label) {
                        return;
                    }
                    let label_plural = #label_plural;
                    let fields = ::std::vec![#implicit_title #(#field_defs),*];
                    builder.__finish_content_type(type_id, ::oxleaf::schema::ContentTypeDef {
                        handle: ::std::string::String::from(#handle),
                        label,
                        label_plural,
                        icon: #icon,
                        routable: #routable,
                        children: ::std::vec![#(::std::string::String::from(
                            <#children as ::oxleaf::schema::ContentType>::HANDLE
                        )),*],
                        title: ::std::string::String::from(#title),
                        page: #page,
                        preview: #preview,
                        tabs: ::std::vec![#(#tab_defs),*],
                        fields,
                    });
                }

                #from_fields

                #to_fields
            }
        };

        #field_rules
        #(#child_rules)*
    })
}

/// `#[derive(Block)]`.
pub(crate) fn block(input: &DeriveInput) -> syn::Result<TokenStream> {
    let fields = named_fields(input, "Block")?;
    let attrs = TypeAttrs::parse(&input.attrs, "block", true)?;
    let labels = Labels::parse(&input.attrs)?;
    no_tabs(&input.attrs)?;
    for field in &fields {
        checks::token_rules(
            &field.handle,
            &field.attrs,
            Container::Block,
            TitleRole::None,
        )?;
    }

    let name = &input.ident;
    let handle = type_handle(attrs.handle.as_ref(), name)?;
    let label = type_label(&handle, &labels);
    let label_plural = type_plural(&labels);
    let help = optional_pairs(labels.help.as_ref());
    let icon = optional_owned(attrs.icon.as_ref().map(LitStr::value).as_deref());
    let field_defs = fields
        .iter()
        .map(|field| field_def(field, None, true))
        .collect::<syn::Result<Vec<_>>>()?;

    let defaults = default_functions(&fields);
    let from_fields = from_fields(&fields)?;
    let to_fields = to_fields(&fields);
    let field_rules = type_rules(&fields, Container::Block, |_| TitleRole::None);
    Ok(quote! {
        const _: () = {
            #defaults

            #[automatically_derived]
            impl ::oxleaf::schema::Block for #name {
                const HANDLE: &'static str = #handle;

                fn describe(builder: &mut ::oxleaf::schema::SchemaBuilder) {
                    let type_id = ::oxleaf::__private::TypeId::of::<Self>();
                    let label = #label;
                    if !builder.__enter_block(type_id, #handle, &label) {
                        return;
                    }
                    let label_plural = #label_plural;
                    let fields = ::std::vec![#(#field_defs),*];
                    builder.__finish_block(type_id, ::oxleaf::schema::BlockDef {
                        handle: ::std::string::String::from(#handle),
                        label,
                        label_plural,
                        help: ::oxleaf::__private::help(#help),
                        icon: #icon,
                        fields,
                    });
                }

                #from_fields

                #to_fields
            }
        };

        #field_rules
    })
}

/// `#[derive(FieldGroup)]`: the group, and the field type of the group used as an embedded
/// struct.
pub(crate) fn field_group(input: &DeriveInput) -> syn::Result<TokenStream> {
    let fields = named_fields(input, "FieldGroup")?;
    let attrs = TypeAttrs::parse(&input.attrs, "field_group", false)?;
    let labels = Labels::parse(&input.attrs)?;
    no_tabs(&input.attrs)?;
    for field in &fields {
        checks::token_rules(
            &field.handle,
            &field.attrs,
            Container::FieldGroup,
            TitleRole::None,
        )?;
    }

    let name = &input.ident;
    let handle = type_handle(attrs.handle.as_ref(), name)?;
    let label = type_label(&handle, &labels);
    let field_defs = fields
        .iter()
        .map(|field| field_def(field, None, true))
        .collect::<syn::Result<Vec<_>>>()?;
    let own_keyed = fields
        .iter()
        .any(|field| field.attrs.shared.is_some() || field.attrs.indexed.is_some());
    let single_line =
        !fields.is_empty() && fields.iter().all(|field| field.attrs.multiline.is_none());
    let field_types = fields.iter().map(|field| field.field_type.sealed("TYPE"));
    let nested_keyed = fields.iter().map(|field| field.field_type.sealed("KEYED"));

    let defaults = default_functions(&fields);
    let from_fields = from_fields(&fields)?;
    let to_fields = to_fields(&fields);
    let field_rules = type_rules(&fields, Container::FieldGroup, |_| TitleRole::None);
    Ok(quote! {
        const _: () = {
            #defaults

            #[automatically_derived]
            impl ::oxleaf::schema::FieldGroup for #name {
                const HANDLE: &'static str = #handle;

                fn describe(builder: &mut ::oxleaf::schema::SchemaBuilder) {
                    let type_id = ::oxleaf::__private::TypeId::of::<Self>();
                    let label = #label;
                    if !builder.__enter_group(type_id, #handle, &label) {
                        return;
                    }
                    let fields = ::std::vec![#(#field_defs),*];
                    builder.__finish_group(type_id, ::oxleaf::schema::GroupDef {
                        handle: ::std::string::String::from(#handle),
                        label,
                        fields,
                    });
                }

                #from_fields

                #to_fields
            }

            #[automatically_derived]
            #[diagnostic::do_not_recommend]
            impl ::oxleaf::schema::FieldValue for #name {}

            #[automatically_derived]
            #[diagnostic::do_not_recommend]
            impl ::oxleaf::__private::SealedFieldValue for #name {
                const TYPE: ::oxleaf::schema::FieldType = ::oxleaf::schema::FieldType::Struct;
                const KEYED: bool = #own_keyed #(|| #nested_keyed)*;
                const CELLS: bool = #single_line #(&& ::oxleaf::__private::fits_cell(#field_types))*;
                type DefaultArg = ::oxleaf::__private::NoDefault;

                fn __describe(
                    builder: &mut ::oxleaf::schema::SchemaBuilder,
                    _: &::oxleaf::__private::FieldAttrs<'_>,
                ) -> ::oxleaf::__private::FieldDescription {
                    ::oxleaf::__private::group_field::<Self>(builder)
                }

                fn __default(_: &::oxleaf::__private::NoDefault) -> ::oxleaf::__private::JsonValue {
                    ::oxleaf::__private::JsonValue::Null
                }

                fn __read(value: &::oxleaf::__private::JsonValue) -> ::core::option::Option<Self> {
                    ::oxleaf::__private::read_group::<Self>(value)
                }

                fn __zero() -> Self {
                    <Self as ::oxleaf::schema::FieldGroup>::from_fields(&::oxleaf::schema::Fields::new())
                }

                fn __write(&self) -> ::oxleaf::__private::JsonValue {
                    ::oxleaf::__private::JsonValue::Object(
                        <Self as ::oxleaf::schema::FieldGroup>::to_fields(self),
                    )
                }
            }
        };

        #field_rules
    })
}

/// `#[derive(BlockSet)]`.
pub(crate) fn block_set(input: &DeriveInput) -> syn::Result<TokenStream> {
    let message = message::BLOCK_SET_ONLY;
    if !input.generics.params.is_empty() || input.generics.where_clause.is_some() {
        return Err(syn::Error::new(input.generics.span(), message));
    }
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new(input.ident.span(), message));
    };
    if data.variants.is_empty() {
        return Err(syn::Error::new(
            input.ident.span(),
            message::EMPTY_BLOCK_SET,
        ));
    }
    let mut variants = Vec::new();
    for variant in &data.variants {
        let Fields::Unnamed(unnamed) = &variant.fields else {
            return Err(syn::Error::new(variant.span(), message));
        };
        let (Some(field), 1) = (unnamed.unnamed.first(), unnamed.unnamed.len()) else {
            return Err(syn::Error::new(variant.span(), message));
        };
        variants.push((&variant.ident, &field.ty, picker_member(&variant.attrs)?));
    }
    let mut groups = Vec::new();
    for attribute in input.attrs.iter().filter(|a| a.path().is_ident("picker")) {
        groups.extend(named_list(attribute)?);
    }
    let group_handles = named_handles(&groups, "picker group")?;
    for (_, _, member) in &variants {
        if let Some(member) = member
            && !groups.iter().any(|group| group.ident == *member)
        {
            return Err(syn::Error::new(
                member.span(),
                message::unknown_picker_group(&member.to_string()),
            ));
        }
    }

    let name = &input.ident;
    let types: Vec<&Type> = variants.iter().map(|(_, ty, _)| *ty).collect();
    let idents: Vec<&Ident> = variants.iter().map(|(ident, _, _)| *ident).collect();
    let group_defs = groups.iter().zip(&group_handles).map(|(group, handle)| {
        let declared = pairs(&group.pairs);
        let members = variants
            .iter()
            .enumerate()
            .filter(|(_, (_, _, member))| member.as_ref() == Some(&group.ident))
            .map(|(index, _)| index);
        quote!(::oxleaf::__private::picker_group(#handle, #declared, &blocks, &[#(#members),*]))
    });

    Ok(quote! {
        const _: () = {
            #[automatically_derived]
            impl ::oxleaf::schema::BlockSet for #name {
                fn describe(builder: &mut ::oxleaf::schema::SchemaBuilder) -> ::oxleaf::schema::BlockSetDef {
                    let blocks: ::std::vec::Vec<::std::string::String> =
                        ::std::vec![#(builder.block::<#types>()),*];
                    let groups = ::std::vec![#(#group_defs),*];
                    ::oxleaf::schema::BlockSetDef { blocks, groups }
                }

                fn type_handle(&self) -> &'static str {
                    match self {
                        #(Self::#idents(_) => <#types as ::oxleaf::schema::Block>::HANDLE,)*
                    }
                }

                fn from_block(
                    type_handle: &str,
                    fields: &::oxleaf::schema::Fields,
                ) -> ::core::option::Option<Self> {
                    #(
                        if type_handle == <#types as ::oxleaf::schema::Block>::HANDLE {
                            return ::core::option::Option::Some(Self::#idents(
                                <#types as ::oxleaf::schema::Block>::from_fields(fields),
                            ));
                        }
                    )*
                    ::core::option::Option::None
                }

                fn to_fields(&self) -> ::oxleaf::schema::Fields {
                    match self {
                        #(Self::#idents(block) => <#types as ::oxleaf::schema::Block>::to_fields(block),)*
                    }
                }
            }
        };
    })
}

/// `#[derive(Options)]`: the options, `Clone`, `Copy`, `PartialEq` and `Eq` (the supertraits of
/// `Options`), and the field type of the enum used without `Option` (a select field).
pub(crate) fn options(input: &DeriveInput) -> syn::Result<TokenStream> {
    let message = message::OPTIONS_ONLY;
    if !input.generics.params.is_empty() || input.generics.where_clause.is_some() {
        return Err(syn::Error::new(input.generics.span(), message));
    }
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new(input.ident.span(), message));
    };
    if data.variants.is_empty() {
        return Err(syn::Error::new(input.ident.span(), message));
    }
    let mut idents = Vec::new();
    let mut values = Vec::new();
    let mut labels = Vec::new();
    let mut seen = HashSet::new();
    for variant in &data.variants {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new(variant.span(), message));
        }
        let (value, span) = option_value(&variant.attrs)?.map_or_else(
            || {
                (
                    kebab_case(&variant.ident.unraw().to_string()),
                    variant.ident.span(),
                )
            },
            |value| (value.value(), value.span()),
        );
        check_type_handle(&value, span)?;
        if !seen.insert(value.clone()) {
            return Err(syn::Error::new(
                span,
                message::duplicate_option_value(&value),
            ));
        }
        idents.push(&variant.ident);
        labels.push(pairs(
            Labels::parse(&variant.attrs)?
                .label
                .as_deref()
                .unwrap_or_default(),
        ));
        values.push(value);
    }

    let name = &input.ident;
    let first = idents[0];
    Ok(quote! {
        const _: () = {
            #[automatically_derived]
            impl ::oxleaf::schema::Options for #name {
                fn options() -> ::std::vec::Vec<::oxleaf::schema::OptionDef> {
                    ::std::vec![#(::oxleaf::__private::option_def(#values, #labels)),*]
                }

                fn value(&self) -> &'static str {
                    match self {
                        #(Self::#idents => #values,)*
                    }
                }

                fn from_value(value: &str) -> ::core::option::Option<Self> {
                    match value {
                        #(#values => ::core::option::Option::Some(Self::#idents),)*
                        _ => ::core::option::Option::None,
                    }
                }
            }

            #[automatically_derived]
            impl ::core::clone::Clone for #name {
                fn clone(&self) -> Self {
                    *self
                }
            }

            #[automatically_derived]
            impl ::core::marker::Copy for #name {}

            #[automatically_derived]
            impl ::core::cmp::PartialEq for #name {
                fn eq(&self, other: &Self) -> bool {
                    ::core::mem::discriminant(self) == ::core::mem::discriminant(other)
                }
            }

            #[automatically_derived]
            impl ::core::cmp::Eq for #name {}

            #[automatically_derived]
            #[diagnostic::do_not_recommend]
            impl ::oxleaf::schema::FieldValue for #name {}

            #[automatically_derived]
            #[diagnostic::do_not_recommend]
            impl ::oxleaf::__private::SealedFieldValue for #name {
                const TYPE: ::oxleaf::schema::FieldType = ::oxleaf::schema::FieldType::Select;
                type DefaultArg = Self;

                fn __describe(
                    _: &mut ::oxleaf::schema::SchemaBuilder,
                    _: &::oxleaf::__private::FieldAttrs<'_>,
                ) -> ::oxleaf::__private::FieldDescription {
                    ::oxleaf::__private::select::<Self>()
                }

                fn __default(value: &Self) -> ::oxleaf::__private::JsonValue {
                    ::oxleaf::__private::option_value(value)
                }

                fn __read(value: &::oxleaf::__private::JsonValue) -> ::core::option::Option<Self> {
                    ::oxleaf::__private::read_option::<Self>(value)
                }

                fn __zero() -> Self {
                    Self::#first
                }

                fn __write(&self) -> ::oxleaf::__private::JsonValue {
                    ::oxleaf::__private::option_value(self)
                }
            }
        };
    })
}
