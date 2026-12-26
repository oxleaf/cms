//! The misuse rules the derives decide from the tokens, for the inputs the compile-fail cases of
//! `crates/oxleaf` do not cover. Each test expands a derive on a struct or enum and asserts the
//! error's message, or that it expands.

use syn::{DeriveInput, parse_quote};

use crate::expand;

/// The error message of an expansion; panics when it expands.
fn error(result: syn::Result<proc_macro2::TokenStream>) -> String {
    match result {
        Ok(_) => panic!("expected a compile error"),
        Err(error) => error.to_string(),
    }
}

fn content_type(input: DeriveInput) -> String {
    error(expand::content_type(&input))
}

fn block(input: DeriveInput) -> String {
    error(expand::block(&input))
}

fn field_group(input: DeriveInput) -> String {
    error(expand::field_group(&input))
}

#[test]
fn valid_declarations_expand() {
    let page: DeriveInput = parse_quote! {
        #[content_type(children(Page, Self), preview = "/", non_routable)]
        #[tabs(main(en = "Main"), extra_info)]
        struct Page {
            #[field(title, required, max = 120)]
            name: String,
            #[field(tab = "extra-info", allow(image), deny(blockquote), headings(2, 3, 4))]
            body: RichText,
            #[field(link_types(page, url, asset))]
            cta: Option<Link>,
            title: Option<i64>,
            #[shared]
            #[indexed]
            r#type: String,
        }
    };
    assert!(expand::content_type(&page).is_ok());
    let tag: DeriveInput = parse_quote! {
        enum Tag {
            #[option(value = "red-1")]
            Red,
            Green,
        }
    };
    assert!(expand::options(&tag).is_ok());
    let set: DeriveInput = parse_quote! {
        #[picker(layout_blocks(en = "Layout"))]
        enum PageBlock {
            #[picker(layout_blocks)]
            Hero(Hero),
            Text(Text),
        }
    };
    assert!(expand::block_set(&set).is_ok());
}

#[test]
fn ce_01_a_struct_with_named_fields_and_no_generics() {
    let message = "`Block` can only be derived for a struct with named fields and no generics";
    assert_eq!(
        block(parse_quote!(
            struct Hero(String);
        )),
        message
    );
    assert_eq!(
        block(parse_quote!(
            struct Hero;
        )),
        message
    );
    assert_eq!(
        block(parse_quote!(
            struct Hero<T> {
                t: T,
            }
        )),
        message
    );
    assert_eq!(
        field_group(parse_quote!(
            enum Row {
                A,
            }
        )),
        "`FieldGroup` can only be derived for a struct with named fields and no generics"
    );
}

#[test]
fn ce_02_block_set_variants_wrap_one_block() {
    let message =
        "`BlockSet` can only be derived for an enum whose variants each wrap one block type";
    for input in [
        parse_quote!(
            struct B {
                a: A,
            }
        ),
        parse_quote!(
            enum B {
                A,
            }
        ),
        parse_quote!(
            enum B {
                A(A, A),
            }
        ),
    ] {
        assert_eq!(error(expand::block_set(&input)), message);
    }
}

#[test]
fn ce_06_field_handles() {
    let long = syn::Ident::new(&"a".repeat(65), proc_macro2::Span::call_site());
    assert!(
        content_type(parse_quote!(struct Page { #long: String })).starts_with(
            "field handles must match ^[a-z][a-z0-9_]*$ and have at most 64 characters"
        )
    );
    assert!(
        block(parse_quote!(
            struct Hero {
                Heading: String,
            }
        ))
        .starts_with("field handles must match ^[a-z][a-z0-9_]*$")
    );
}

#[test]
fn ce_07_title_and_tabs_only_on_content_types() {
    assert_eq!(
        block(parse_quote!(
            struct Hero {
                #[field(title)]
                heading: String,
            }
        )),
        "`title` is only allowed on fields of a content type"
    );
    assert_eq!(
        field_group(parse_quote!(
            struct Row {
                #[field(tab = "main")]
                name: String,
            }
        )),
        "`tab` is only allowed on fields of a content type"
    );
    assert_eq!(
        block(parse_quote!(
            #[tabs(main)]
            struct Hero {
                heading: String,
            }
        )),
        "`#[tabs]` is only allowed on a content type, because `tab` is only allowed on fields of a content type"
    );
    assert!(
        field_group(parse_quote!(
            #[tabs(main)]
            struct Row {
                name: String,
            }
        ))
        .contains("is only allowed on fields of a content type")
    );
}

#[test]
fn ce_10_headings_need_the_heading_feature() {
    assert_eq!(
        content_type(parse_quote!(
            struct Page {
                #[field(headings(2), deny(heading))]
                body: RichText,
            }
        )),
        "`headings` is not allowed on this field type"
    );
}

#[test]
fn ce_11_unknown_keys_in_every_attribute() {
    for input in [
        parse_quote!(
            #[content_type(route = "/")]
            struct Page {
                title: String,
            }
        ),
        parse_quote!(
            struct Page {
                #[field(route)]
                title: String,
            }
        ),
        parse_quote!(
            struct Page {
                #[shared(route)]
                title: String,
            }
        ),
        parse_quote!(
            struct Page {
                #[indexed(route)]
                title: String,
            }
        ),
        parse_quote!(
            struct Page {
                #[field(accept(route))]
                cover: Option<AssetId>,
            }
        ),
        parse_quote!(
            struct Page {
                #[field(link_types(route))]
                cta: Option<Link>,
            }
        ),
        parse_quote!(
            struct Page {
                #[field(allow(route))]
                body: RichText,
            }
        ),
        parse_quote!(
            struct Page {
                #[field(deny(route))]
                body: RichText,
            }
        ),
    ] {
        assert_eq!(content_type(input), "unknown option `route`");
    }
    assert_eq!(
        block(parse_quote!(
            #[block(route = "x")]
            struct Hero {
                heading: String,
            }
        )),
        "unknown option `route`"
    );
    assert_eq!(
        field_group(parse_quote!(
            #[field_group(icon = "x")]
            struct Row {
                name: String,
            }
        )),
        "unknown option `icon`"
    );
    let tag: DeriveInput = parse_quote!(
        enum Tag {
            #[option(name = "red")]
            Red,
        }
    );
    assert_eq!(error(expand::options(&tag)), "unknown option `name`");
}

#[test]
fn ce_11_a_feature_in_allow_and_deny() {
    assert_eq!(
        content_type(parse_quote!(
            struct Page {
                #[field(allow(code), deny(code))]
                body: RichText,
            }
        )),
        "unknown option `code` in `deny`: a rich text feature is in `allow` or in `deny`, not in both"
    );
}

#[test]
fn ce_13_and_ce_14_from_the_tokens() {
    assert_eq!(
        content_type(parse_quote!(
            struct Page {
                #[field(title, multiline)]
                name: String,
            }
        )),
        "the title field must be a single-line text field"
    );
    assert_eq!(
        content_type(parse_quote!(
            struct Page {
                #[field(multiline)]
                title: String,
            }
        )),
        "a content type has exactly one title field: without `#[field(title)]` it is the field named `title`, and the title field must be a single-line text field"
    );
    // With a marked title field, a field named `title` is an ordinary field.
    let page: DeriveInput = parse_quote! {
        struct Page { #[field(title)] name: String, #[field(multiline)] title: String }
    };
    assert!(expand::content_type(&page).is_ok());
    assert_eq!(
        content_type(parse_quote!(
            struct Page {
                #[field(title)]
                a: String,
                #[field(title)]
                b: String,
                #[field(title)]
                c: String,
            }
        )),
        "a content type has exactly one title field, and `#[field(title)]` is already on `a`"
    );
}

#[test]
fn ce_15_a_tab_without_tabs() {
    assert_eq!(
        content_type(parse_quote!(
            struct Page {
                title: String,
                #[field(tab = "main")]
                notes: String,
            }
        )),
        "unknown tab `main`: the content type declares no `#[tabs(...)]`"
    );
    assert_eq!(
        content_type(parse_quote!(
            #[tabs(main_info)]
            struct Page {
                title: String,
                #[field(tab = "main_info")]
                notes: String,
            }
        )),
        "unknown tab `main_info`: `#[tabs(...)]` does not declare it"
    );
}

#[test]
fn ce_16_and_ce_25_preview_and_page() {
    assert_eq!(
        content_type(parse_quote!(
            #[content_type(preview = "/x")]
            struct Page {
                title: String,
            }
        )),
        "`preview` is only allowed on a non-routable content type"
    );
    for path in ["", "/a/", "/a//b", "/a b", "/a?b", "/a#b"] {
        let input: DeriveInput = parse_quote!(
            #[content_type(non_routable, preview = #path)]
            struct Settings {
                title: String,
            }
        );
        assert!(
            content_type(input).starts_with("a preview target is a path that starts with /"),
            "{path}"
        );
    }
}

#[test]
fn ce_18_every_handle_is_a_type_handle() {
    let message = "handles must be lowercase kebab-case";
    assert!(
        block(parse_quote!(
            #[block(handle = "Call To Action")]
            struct Cta {
                text: String,
            }
        ))
        .starts_with(message)
    );
    assert!(
        field_group(parse_quote!(
            #[field_group(handle = "menu--item")]
            struct Item {
                a: String,
            }
        ))
        .starts_with(message)
    );
    assert!(
        content_type(parse_quote!(
            #[tabs(Main)]
            struct Page {
                title: String,
            }
        ))
        .starts_with(message)
    );
    let tag: DeriveInput = parse_quote!(
        enum Tag {
            #[option(value = "Red")]
            Red,
        }
    );
    assert!(error(expand::options(&tag)).starts_with(message));
    let set: DeriveInput = parse_quote!(
        #[picker(Layout)]
        enum B {
            #[picker(Layout)]
            Hero(Hero),
        }
    );
    assert!(error(expand::block_set(&set)).starts_with(message));
    // A handle derived from a type name follows the same rule.
    assert!(
        content_type(parse_quote!(
            struct Café {
                title: String,
            }
        ))
        .starts_with(message)
    );
}

#[test]
fn ce_19_and_ce_20_options() {
    let message = "`Options` can only be derived for an enum with unit variants";
    for input in [
        parse_quote!(
            enum Tag {}
        ),
        parse_quote!(
            struct Tag {
                a: String,
            }
        ),
        parse_quote!(
            enum Tag {
                Red { a: u8 },
            }
        ),
    ] {
        assert!(error(expand::options(&input)).starts_with(message));
    }
    // A derived value can collide with an explicit one.
    let tag: DeriveInput = parse_quote!(
        enum Tag {
            Red,
            #[option(value = "red")]
            Crimson,
        }
    );
    assert_eq!(error(expand::options(&tag)), "duplicate option value `red`");
}

#[test]
fn ce_22_min_above_max() {
    assert_eq!(
        content_type(parse_quote!(
            struct Page {
                title: String,
                #[field(min = 1.5, max = -2)]
                ratio: f64,
            }
        )),
        "`min` must not be greater than `max`"
    );
}

#[test]
fn ce_23_label_pairs() {
    let message = r#"labels take language = "text" pairs"#;
    for input in [
        parse_quote!(
            struct Page {
                #[label]
                title: String,
            }
        ),
        parse_quote!(
            struct Page {
                #[label = "Title"]
                title: String,
            }
        ),
        parse_quote!(
            struct Page {
                #[label(en)]
                title: String,
            }
        ),
        parse_quote!(
            struct Page {
                #[label(en = 1)]
                title: String,
            }
        ),
        parse_quote!(
            struct Page {
                #[label(en = TITLE)]
                title: String,
            }
        ),
        parse_quote!(
            struct Page {
                #[help(EN = "Help")]
                title: String,
            }
        ),
        parse_quote!(
            #[label_plural(eng = "Pages")]
            struct Page {
                title: String,
            }
        ),
        parse_quote!(
            #[tabs(main(english = "Main"))]
            struct Page {
                title: String,
            }
        ),
        parse_quote!(
            #[tabs(main = "Main")]
            struct Page {
                title: String,
            }
        ),
    ] {
        assert_eq!(content_type(input), message);
    }
}

/// A value inside `depth` invisible groups, the way a declarative macro hands a `$text:literal` or
/// `$text:expr` fragment to a derive: one group per macro the value went through.
fn forwarded(value: &proc_macro2::TokenStream, depth: usize) -> proc_macro2::TokenStream {
    (0..depth).fold(value.clone(), |inner, _| {
        proc_macro2::TokenTree::from(proc_macro2::Group::new(proc_macro2::Delimiter::None, inner))
            .into()
    })
}

/// The expansions of the five places that take `language = "text"` pairs (`#[label]`,
/// `#[label_plural]`, `#[help]`, a tab and a picker group), each with `value` as the text of its
/// one pair.
fn every_pair_with(value: &proc_macro2::TokenStream) -> Vec<syn::Result<proc_macro2::TokenStream>> {
    let label: DeriveInput = parse_quote!(
        struct Page {
            #[label(nl = #value)]
            title: String,
        }
    );
    let label_plural: DeriveInput = parse_quote!(
        #[label_plural(nl = #value)]
        struct Page {
            title: String,
        }
    );
    let help: DeriveInput = parse_quote!(
        struct Page {
            #[help(nl = #value)]
            title: String,
        }
    );
    let tab: DeriveInput = parse_quote!(
        #[tabs(main(nl = #value))]
        struct Page {
            title: String,
        }
    );
    let group: DeriveInput = parse_quote!(
        #[picker(product(nl = #value))]
        enum ProductBlock {
            #[picker(product)]
            Teaser(Teaser),
        }
    );
    vec![
        expand::content_type(&label),
        expand::content_type(&label_plural),
        expand::content_type(&help),
        expand::content_type(&tab),
        expand::block_set(&group),
    ]
}

#[test]
fn ce_23_a_forwarded_string_literal_is_the_text_at_any_depth() {
    for depth in [0, 1, 2, 3] {
        let value = forwarded(&quote::quote!("Titel"), depth);
        for expansion in every_pair_with(&value) {
            let tokens = expansion
                .unwrap_or_else(|error| panic!("depth {depth}: {error}"))
                .to_string();
            assert!(tokens.contains("\"Titel\""), "depth {depth}: {tokens}");
        }
    }
}

#[test]
fn ce_23_a_forwarded_value_that_is_not_a_string_literal_is_rejected() {
    let message = r#"labels take language = "text" pairs"#;
    for value in [
        quote::quote!(1),
        quote::quote!(TITLE),
        quote::quote!(("Titel")),
        quote::quote!(concat!("Ti", "tel")),
        quote::quote!(-1),
    ] {
        for depth in [1, 2] {
            for expansion in every_pair_with(&forwarded(&value, depth)) {
                assert_eq!(error(expansion), message, "{value} at depth {depth}");
            }
        }
    }
}

#[test]
fn ce_26_keyed_fields_of_a_block() {
    assert_eq!(
        block(parse_quote!(
            struct Hero {
                #[indexed]
                heading: String,
            }
        )),
        "`#[indexed]` is not allowed inside a block or a list item"
    );
}

#[test]
fn rules_without_a_ce_number() {
    assert_eq!(
        content_type(parse_quote!(
            struct Page {
                #[field(width = "wide")]
                title: String,
            }
        )),
        r#"`width` is "full" or "half""#
    );
    for levels in [quote::quote!(headings()), quote::quote!(headings(7))] {
        let input: DeriveInput = parse_quote!(
            struct Page {
                title: String,
                #[field(#levels)]
                body: RichText,
            }
        );
        assert_eq!(
            content_type(input),
            "`headings` takes heading levels from 1 to 6"
        );
    }
    assert_eq!(
        content_type(parse_quote!(
            struct Page {
                #[field(required = true)]
                title: String,
            }
        )),
        "`required` takes no value"
    );
    assert_eq!(
        content_type(parse_quote!(
            #[tabs(main, main)]
            struct Page {
                title: String,
            }
        )),
        "duplicate tab `main`"
    );
    let set: DeriveInput = parse_quote!(
        #[picker(layout)]
        enum B {
            #[picker(media)]
            Hero(Hero),
        }
    );
    assert_eq!(
        error(expand::block_set(&set)),
        "unknown picker group `media`: `#[picker(...)]` on the enum does not declare it"
    );
}

#[test]
fn monospace_needs_multiline() {
    assert_eq!(
        content_type(parse_quote!(
            struct Page {
                #[field(monospace)]
                code: String,
            }
        )),
        "`monospace` requires `multiline` on a text field"
    );
}

#[test]
fn table_takes_no_value() {
    assert_eq!(
        content_type(parse_quote!(
            struct Page {
                #[field(table = true)]
                rows: List<Row>,
            }
        )),
        "`table` takes no value"
    );
}
