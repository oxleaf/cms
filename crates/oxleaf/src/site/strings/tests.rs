use serde_json::json;

use super::*;

const SOURCE: &str = r#"{
    "cta.local": {"text":"Source","description":"A button"},
    "cta.region": {"text":"Source","description":"A button"},
    "cta.language": {"text":"Source","description":"A button"},
    "cta.group": {"text":"Source","description":"A button"},
    "cta.source": {"text":"Source","description":"A button"},
    "cta.hide": {"text":"Source","description":"A button"}
}"#;

const SITES: [(&str, &str, &str); 3] = [
    ("main", "store", "nl"),
    ("vienna", "store", "de-AT"),
    ("graz", "store", "de-AT"),
];

#[test]
fn strings_resolve_site_locale_base_group_and_source_in_order() {
    let mut ox = Oxleaf::new();
    let files = ox
        .strings("en", SOURCE)
        .locale("nl", r#"{"cta.group":"Groep","cta.hide":"Groep"}"#)
        .locale(
            "de",
            r#"{"cta.language":"Sprache","cta.region":"Sprache","cta.group":""}"#,
        )
        .locale(
            "de-at",
            r#"{"cta.region":"Österreich","cta.local":"Österreich","cta.language":""}"#,
        )
        .site(
            "vienna",
            r#"{"cta.local":"Wien","cta.hide":{"empty":true}}"#,
        );
    let bundles = files
        .compile(SITES.into_iter())
        .expect("resolve the messages");
    let vienna = &bundles["vienna"];
    assert_eq!(
        json!(vienna),
        json!({
            "cta.local":"Wien","cta.region":"Österreich","cta.language":"Sprache",
            "cta.group":"Groep","cta.source":"Source","cta.hide":""
        })
    );
    assert_eq!(
        vienna
            .missing()
            .iter()
            .map(|row| (
                row.key.as_str(),
                row.fallback.as_str(),
                row.fallback_locale.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            ("cta.group", "group", "nl"),
            ("cta.language", "language", "de"),
            ("cta.source", "source", "en")
        ]
    );
    let graz = &bundles["graz"];
    assert_eq!(
        graz.translate("cta.local", &Map::new()).expect("text"),
        "Österreich"
    );
    assert_eq!(
        graz.translate("cta.hide", &Map::new()).expect("text"),
        "Groep"
    );
    assert!(graz.translate("cta.unknown", &Map::new()).is_err());
    assert_ne!(vienna.once_key(), graz.once_key());
}

#[test]
fn strings_custom_fallbacks_are_local_to_the_site_and_never_recursive() {
    let mut ox = Oxleaf::new();
    let files = ox
        .strings("en", SOURCE)
        .locale("nl", r#"{"cta.local":"Groep"}"#)
        .locale("de", r#"{"cta.local":"Sprache"}"#)
        .fallbacks("vienna", ["nl"])
        .fallbacks("graz", []);
    let bundles = files
        .compile(SITES.into_iter())
        .expect("configured fallback");
    assert_eq!(json!(bundles["vienna"])["cta.local"], "Groep");
    assert_eq!(json!(bundles["graz"])["cta.local"], "Source");
    files.fallbacks("vienna", ["de-at"]);
    assert!(
        files
            .compile(SITES.into_iter())
            .unwrap_err()
            .contains("repeated")
    );
    files.fallbacks("vienna", ["de", "nl", "de"]);
    assert!(
        files
            .compile(SITES.into_iter())
            .unwrap_err()
            .contains("repeated")
    );
}

#[test]
fn strings_reject_bad_json_duplicate_keys_unknown_keys_and_bad_icu_at_boot() {
    for source in [
        "{",
        r#"{"unnamespaced":{"text":"A","description":"B"}}"#,
        r#"{"cta.open":{"text":"A","description":""}}"#,
        r#"{"cta.open":{"text":"A","description":"B"},"cta.open":{"text":"C","description":"D"}}"#,
        r#"{"cta.open":{"text":"A","description":"B","other":true}}"#,
        r#"{"cta.open":{"text":"{count, plural, other {items}}","description":"B"}}"#,
        r#"{"cta.open":{"text":"{x, select, red {yes}}","description":"B"}}"#,
    ] {
        let mut ox = Oxleaf::new();
        assert!(
            ox.strings("en", source).compile(SITES.into_iter()).is_err(),
            "{source}"
        );
    }
    for translation in [
        r#"{"cta.local":"{other}"}"#,
        r#"{"cta.unknown":"Missing"}"#,
        r#"{"cta.local":{"empty":false}}"#,
        r#"{"cta.local":{"empty":true,"text":"not empty"}}"#,
        r#"{"cta.local":"one","cta.local":"two"}"#,
    ] {
        let mut ox = Oxleaf::new();
        assert!(
            ox.strings("en", SOURCE)
                .locale("nl", translation)
                .compile(SITES.into_iter())
                .is_err(),
            "{translation}"
        );
    }
    let mut ox = Oxleaf::new();
    assert!(
        ox.strings("en", SOURCE)
            .site("unknown", "{}")
            .compile(SITES.into_iter())
            .is_err()
    );
}

#[test]
fn strings_use_the_supplied_messages_locale_for_icu_rules_including_fallbacks() {
    let mut ox = Oxleaf::new();
    let files = ox.strings("en", r#"{
        "cart.items":{"text":"{who}: {n, plural, =0 {None} one {One} other {# more}}","description":"Basket"},
        "cart.people":{"text":"{n, plural, one {one person} other {# people}}","description":"People"}
    }"#).locale("pl", r#"{
        "cart.items":"{who}: {n, plural, =0 {Brak} one {# rzecz} few {# rzeczy} many {# rzeczy!} other {# sztuki}}"
    }"#);
    let sites = files
        .compile([("shop", "main", "pl")].into_iter())
        .expect("Polish catalogue");
    let strings = &sites["shop"];
    for (count, output) in [
        (0.0, "Brak"),
        (1.0, "1 rzecz"),
        (2.0, "2 rzeczy"),
        (12.0, "12 rzeczy!"),
        (1.5, "1.5 sztuki"),
    ] {
        assert_eq!(
            strings
                .translate(
                    "cart.items",
                    json!({"who":"Jan", "n":count}).as_object().unwrap()
                )
                .unwrap(),
            format!("Jan: {output}")
        );
    }
    assert_eq!(
        strings
            .translate("cart.people", json!({"n":2}).as_object().unwrap())
            .unwrap(),
        "2 people"
    );
    assert_eq!(
        json!(strings)["cart.people"],
        json!({
            "locale": "en",
            "parts": [{"plural":{"name":"n","cases":{
                "one":[{"text":"one person"}],
                "other":["pound", {"text":" people"}]
            }}}]
        })
    );
    assert!(strings.translate("cart.items", &Map::new()).is_err());
    assert!(
        strings
            .translate("cart.people", json!({"n":"two"}).as_object().unwrap())
            .is_err()
    );
}

#[test]
fn strings_icu_handles_nested_select_exact_counts_quotes_and_plain_text() {
    let rules = message::rules("en").unwrap();
    let pattern = "It''s '{literal}' {n, plural, =0 {empty} one {# item} other {{kind, select, book {# books} other {# items}}}} for {name}";
    let (message, _) = Message::compile(pattern, "en", &rules).unwrap();
    let args = json!({"name":"<Ada>", "n":3, "kind":"book"});
    assert_eq!(
        message.format(args.as_object().unwrap()).unwrap(),
        "It's {literal} 3 books for <Ada>"
    );
    let (values, _) = Message::compile("{a}/{b}/{c}", "en", &rules).unwrap();
    let args = json!({"a": 1.0, "b": -0.0, "c": true});
    assert_eq!(
        values.format(args.as_object().unwrap()).unwrap(),
        "1/0/true"
    );
    for text in [
        "{}",
        "x {",
        "x }",
        "{n, ordinal}",
        "{name, number}",
        "{n, plural, one {x}}",
        "{n, plural, one {x} x {y} other {y}}",
        "{n, plural, one {x} other {x} other {y}}",
        "{n, plural, =1b {x} one {x} other {x}}",
        "{n, plural, one {x} other {x}",
    ] {
        assert!(Message::compile(text, "en", &rules).is_err(), "{text}");
    }
}
