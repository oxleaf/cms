//! MSITE: sites and site groups in code, their origins and their boot validation.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.

use oxleaf::Oxleaf;
use oxleaf::schema::SchemaDescription;
use oxleaf::site::{Site, SiteConfigError, SiteGroup, SiteRegistry};
use oxleaf::testing::{Fixture, TestApp};
use serde_json::Value;

use crate::schemas::hosts::{Doc, GroupDef, Hosts};
use crate::schemas::shape;

/// The one error of a boot that fails with exactly one error.
fn only(errors: Vec<SiteConfigError>) -> SiteConfigError {
    assert_eq!(errors.len(), 1, "{errors:#?}");
    errors.into_iter().next().expect("one error")
}

/// Whether the list holds an error with this code that names this site.
fn has_site_error(errors: &[SiteConfigError], code: &str, site: &str) -> bool {
    errors
        .iter()
        .any(|error| error.code == code && error.site.as_deref() == Some(site))
}

/// A site as AC-MSITE-01 names it: handle, name, locale, prefix.
type SiteFacts<'a> = (&'a str, &'a str, &'a str, &'a str);

#[laravel::test]
async fn ac_msite_01_the_ux_fixture_has_two_groups_and_three_sites_in_order() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let registry = app.resolve::<SiteRegistry>();

    let groups: Vec<(&str, &str, Vec<SiteFacts<'_>>)> = registry
        .groups()
        .iter()
        .map(|group| {
            let sites = group
                .sites()
                .iter()
                .map(|site| (site.handle(), site.name(), site.locale(), site.prefix()))
                .collect();
            (group.handle(), group.name(), sites)
        })
        .collect();
    assert_eq!(
        groups,
        [
            (
                "demo",
                "Oxleaf Demo",
                vec![
                    ("demo-en", "English", "en", ""),
                    ("demo-nl", "Nederlands", "nl", "/nl"),
                ]
            ),
            (
                "brand-b",
                "Brand B",
                vec![("brand-b-en", "Brand B", "en", "")]
            ),
        ]
    );
    let sites: Vec<&str> = registry.sites().map(Site::handle).collect();
    assert_eq!(sites, ["demo-en", "demo-nl", "brand-b-en"]);
}

#[laravel::test]
async fn ac_msite_02_a_site_takes_its_origin_from_its_variable() {
    let registry = Hosts::new().registry().await;

    let site = registry.site("alpha-nl").expect("alpha-nl");
    assert_eq!(site.origin(), "https://alpha.test");
    assert_eq!(site.host_key(), "alpha.test");
    assert_eq!(site.prefix(), "/nl");
    assert_eq!(site.url("/over-ons"), "https://alpha.test/nl/over-ons");
}

#[laravel::test]
async fn ac_msite_03_another_environment_gives_another_origin_and_nothing_else() {
    let registry = Hosts::new()
        .except("OXLEAF_SITE_ALPHA_NL_URL", "http://staging.alpha.test:8080")
        .registry()
        .await;

    let site = registry.site("alpha-nl").expect("alpha-nl");
    assert_eq!(site.origin(), "http://staging.alpha.test:8080");
    assert_eq!(site.host_key(), "staging.alpha.test:8080");
    // The handle, locale and prefix of AC-MSITE-02.
    assert_eq!(site.handle(), "alpha-nl");
    assert_eq!(site.locale(), "nl");
    assert_eq!(site.prefix(), "/nl");
}

#[laravel::test]
async fn ac_msite_04_a_site_without_its_variable_stops_the_boot() {
    let errors = Hosts::new()
        .unset("OXLEAF_SITE_ALPHA_NL_URL")
        .boot_failure()
        .await;

    let error = only(errors);
    assert_eq!(error.code, "site.url_missing");
    assert_eq!(error.site.as_deref(), Some("alpha-nl"));
    assert_eq!(error.variable.as_deref(), Some("OXLEAF_SITE_ALPHA_NL_URL"));
}

#[laravel::test]
async fn ac_msite_05_a_variable_of_only_spaces_is_unset() {
    let errors = Hosts::new()
        .except("OXLEAF_SITE_BETA_EN_URL", "   ")
        .boot_failure()
        .await;

    let error = only(errors);
    assert_eq!(error.code, "site.url_missing");
    assert_eq!(error.site.as_deref(), Some("beta-en"));
}

#[laravel::test]
async fn ac_msite_06_a_value_that_is_no_origin_stops_the_boot() {
    for value in [
        "alpha.test",
        "ftp://alpha.test",
        "https://alpha.test/shop",
        "https://alpha.test?x=1",
        "https://alpha.test#top",
        "https://user@alpha.test",
        "https://ålpha.test",
    ] {
        let errors = Hosts::new()
            .except("OXLEAF_SITE_BETA_EN_URL", value)
            .boot_failure()
            .await;

        assert_eq!(errors.len(), 1, "{value}: {errors:#?}");
        let error = &errors[0];
        assert_eq!(error.code, "site.url_invalid", "{value}");
        assert_eq!(error.site.as_deref(), Some("beta-en"), "{value}");
        assert_eq!(
            error.variable.as_deref(),
            Some("OXLEAF_SITE_BETA_EN_URL"),
            "{value}"
        );
    }
}

#[laravel::test]
async fn ac_msite_07_an_origin_is_canonical() {
    let registry = Hosts::new()
        .except("OXLEAF_SITE_BETA_EN_URL", "HTTPS://Beta.Test.:443/")
        .registry()
        .await;

    let site = registry.site("beta-en").expect("beta-en");
    assert_eq!(site.origin(), "https://beta.test");
    assert_eq!(site.host_key(), "beta.test");
}

#[laravel::test]
async fn ac_msite_08_two_sites_with_one_address_stop_the_boot() {
    let errors = Hosts::new()
        .changed(|schema| schema.site("alpha-be").prefix = Some("/nl".to_owned()))
        .boot_failure()
        .await;

    let error = only(errors);
    assert_eq!(error.code, "site.address_duplicate");
    assert_eq!(error.site.as_deref(), Some("alpha-be"));
    assert!(error.message.contains("alpha-nl"), "{}", error.message);
}

#[laravel::test]
async fn ac_msite_09_the_scheme_plays_no_part_in_an_address() {
    let errors = Hosts::new()
        .except("OXLEAF_SITE_ALPHA_NL_URL", "http://alpha.test")
        .changed(|schema| schema.site("alpha-nl").prefix = Some(String::new()))
        .boot_failure()
        .await;

    let error = only(errors);
    assert_eq!(error.code, "site.address_duplicate");
    assert_eq!(error.site.as_deref(), Some("alpha-nl"));
}

#[laravel::test]
async fn ac_msite_10_sites_on_one_host_may_nest_their_prefixes() {
    let app = Hosts::new().builder().try_build().await;

    let app = match app {
        Ok(app) => app,
        Err(failure) => panic!("the boot failed: {}", failure.message),
    };
    // Three sites share the host key `alpha.test`, with the prefixes "", /nl and /nl/be.
    let registry = app.resolve::<SiteRegistry>();
    let on_alpha: Vec<(&str, &str)> = registry
        .sites()
        .filter(|site| site.host_key() == "alpha.test")
        .map(|site| (site.handle(), site.prefix()))
        .collect();
    assert_eq!(
        on_alpha,
        [
            ("alpha-en", ""),
            ("alpha-nl", "/nl"),
            ("alpha-be", "/nl/be")
        ]
    );
}

#[laravel::test]
async fn ac_msite_11_a_site_handle_is_unique_across_the_install() {
    let errors = Hosts::new()
        .changed(|schema| schema.site("beta-en").handle = "alpha-en".to_owned())
        .boot_failure()
        .await;

    assert!(
        has_site_error(&errors, "site.duplicate", "alpha-en"),
        "{errors:#?}"
    );
}

#[laravel::test]
async fn ac_msite_12_a_group_handle_is_unique() {
    let errors = Hosts::new()
        .changed(|schema| schema.group("beta").handle = "alpha".to_owned())
        .boot_failure()
        .await;

    assert!(
        errors
            .iter()
            .any(|error| error.code == "site.group_duplicate"
                && error.site_group.as_deref() == Some("alpha")),
        "{errors:#?}"
    );
}

#[laravel::test]
async fn ac_msite_13_a_site_handle_is_a_type_handle() {
    let long = "a".repeat(65);
    for handle in ["Beta_EN", "1beta", "beta--en", long.as_str()] {
        let errors = Hosts::new()
            .changed(|schema| schema.site("beta-en").handle = handle.to_owned())
            .boot_failure()
            .await;

        assert!(
            has_site_error(&errors, "site.handle_invalid", handle),
            "{handle}: {errors:#?}"
        );
    }
}

#[laravel::test]
async fn ac_msite_14_an_app_without_a_site_group_does_not_boot() {
    let mut builder = TestApp::builder().configure(|ox| {
        ox.content_type::<Doc>();
    });
    for (name, value) in crate::schemas::hosts::E_HOSTS {
        builder = builder.env(name, value);
    }

    let failure = builder
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    let error = only(failure.site_errors);
    assert_eq!(error.code, "site.no_groups");
}

#[laravel::test]
async fn ac_msite_15_a_group_without_a_site_stops_the_boot() {
    let errors = Hosts::new()
        .changed(|schema| {
            schema.groups.push(GroupDef {
                handle: "gamma".to_owned(),
                name: None,
                sites: Vec::new(),
            });
        })
        .boot_failure()
        .await;

    let error = only(errors);
    assert_eq!(error.code, "site.group_empty");
    assert_eq!(error.site_group.as_deref(), Some("gamma"));
}

#[laravel::test]
async fn ac_msite_16_a_site_without_a_locale_stops_the_boot() {
    let errors = Hosts::new()
        .changed(|schema| schema.site("beta-en").locale = None)
        .boot_failure()
        .await;

    let error = only(errors);
    assert_eq!(error.code, "site.locale_missing");
    assert_eq!(error.site.as_deref(), Some("beta-en"));
}

#[laravel::test]
async fn ac_msite_17_a_locale_is_a_language_tag() {
    for locale in ["english", "en_GB", "e", "en-"] {
        let errors = Hosts::new()
            .changed(|schema| schema.site("beta-en").locale = Some(locale.to_owned()))
            .boot_failure()
            .await;

        assert_eq!(errors.len(), 1, "{locale}: {errors:#?}");
        assert_eq!(errors[0].code, "site.locale_invalid", "{locale}");
        assert_eq!(errors[0].site.as_deref(), Some("beta-en"), "{locale}");
    }
}

#[laravel::test]
async fn ac_msite_18_a_locale_is_canonical() {
    let registry = Hosts::new()
        .changed(|schema| {
            schema.site("beta-en").locale = Some("EN-gb".to_owned());
            schema.site("alpha-be").locale = Some("ZH-hant-tw".to_owned());
        })
        .registry()
        .await;

    assert_eq!(registry.site("beta-en").map(Site::locale), Some("en-GB"));
    assert_eq!(
        registry.site("alpha-be").map(Site::locale),
        Some("zh-Hant-TW")
    );
}

#[laravel::test]
async fn ac_msite_19_a_prefix_is_segments_without_a_trailing_slash() {
    for prefix in ["shop", "/shop/", "/Shop", "/sh op", "//shop", "/shop_1"] {
        let errors = Hosts::new()
            .changed(|schema| schema.site("beta-en").prefix = Some(prefix.to_owned()))
            .boot_failure()
            .await;

        assert_eq!(errors.len(), 1, "{prefix}: {errors:#?}");
        assert_eq!(errors[0].code, "site.prefix_invalid", "{prefix}");
        assert_eq!(errors[0].site.as_deref(), Some("beta-en"), "{prefix}");
    }
}

#[laravel::test]
async fn ac_msite_20_the_prefix_slash_is_the_empty_prefix() {
    let registry = Hosts::new()
        .changed(|schema| schema.site("beta-en").prefix = Some("/".to_owned()))
        .registry()
        .await;

    let site = registry.site("beta-en").expect("beta-en");
    assert_eq!(site.prefix(), "");
    assert_eq!(site.url("/"), "https://beta.test:8443/");
}

#[laravel::test]
async fn ac_msite_21_a_prefix_cannot_start_with_a_reserved_segment() {
    for prefix in ["/up", "/storage", "/vendor/x", "/build"] {
        let errors = Hosts::new()
            .changed(|schema| schema.site("beta-en").prefix = Some(prefix.to_owned()))
            .boot_failure()
            .await;

        assert_eq!(errors.len(), 1, "{prefix}: {errors:#?}");
        assert_eq!(errors[0].code, "site.prefix_reserved", "{prefix}");
        assert_eq!(errors[0].site.as_deref(), Some("beta-en"), "{prefix}");
    }
}

#[laravel::test]
async fn ac_msite_22_admin_is_reserved_only_on_the_admin_host() {
    let hosts =
        Hosts::new().changed(|schema| schema.site("beta-en").prefix = Some("/admin".to_owned()));

    // The host of beta-en is not the admin origin: the boot succeeds.
    let registry = hosts.registry().await;
    assert_eq!(registry.site("beta-en").map(Site::prefix), Some("/admin"));

    let errors = hosts
        .except("OXLEAF_ADMIN_URL", "https://beta.test:8443")
        .boot_failure()
        .await;
    let error = only(errors);
    assert_eq!(error.code, "site.prefix_reserved");
    assert_eq!(error.site.as_deref(), Some("beta-en"));
}

#[laravel::test]
async fn ac_msite_23_every_error_is_listed_in_order() {
    let errors = Hosts::new()
        .changed(|schema| schema.site("alpha-nl").locale = Some("nederlands".to_owned()))
        .unset("OXLEAF_SITE_ALPHA_NL_URL")
        .unset("OXLEAF_SITE_BETA_EN_URL")
        .boot_failure()
        .await;

    let listed: Vec<(&str, Option<&str>)> = errors
        .iter()
        .map(|error| (error.code, error.site.as_deref()))
        .collect();
    assert_eq!(
        listed,
        [
            ("site.locale_invalid", Some("alpha-nl")),
            ("site.url_missing", Some("alpha-nl")),
            ("site.url_missing", Some("beta-en")),
        ]
    );
}

#[laravel::test]
async fn ac_msite_24_the_admin_origin_defaults_to_app_url_and_must_be_an_origin() {
    let registry = Hosts::new().unset("OXLEAF_ADMIN_URL").registry().await;
    assert_eq!(registry.admin_origin(), "https://app.test");

    let errors = Hosts::new()
        .except("OXLEAF_ADMIN_URL", "admin.test")
        .boot_failure()
        .await;
    let error = only(errors);
    assert_eq!(error.code, "site.admin_url_invalid");
    assert_eq!(error.variable.as_deref(), Some("OXLEAF_ADMIN_URL"));
}

#[laravel::test]
async fn ac_msite_25_a_name_defaults_to_the_humanized_handle() {
    let registry = Hosts::new()
        .changed(|schema| {
            schema.group("beta").name = None;
            schema.site("beta-en").name = None;
        })
        .registry()
        .await;

    assert_eq!(registry.group("beta").map(SiteGroup::name), Some("Beta"));
    assert_eq!(registry.site("beta-en").map(Site::name), Some("Beta en"));
}

#[laravel::test]
async fn the_registry_holds_the_groups_and_sites_in_declaration_order() {
    let registry = Hosts::new().registry().await;

    let groups: Vec<(&str, &str)> = registry
        .groups()
        .iter()
        .map(|group| (group.handle(), group.name()))
        .collect();
    assert_eq!(groups, [("alpha", "Alpha"), ("beta", "Beta")]);
    let sites: Vec<(&str, &str, &str, &str, &str)> = registry
        .sites()
        .map(|site| {
            (
                site.handle(),
                site.name(),
                site.locale(),
                site.site_group(),
                site.prefix(),
            )
        })
        .collect();
    assert_eq!(
        sites,
        [
            ("alpha-en", "Alpha EN", "en", "alpha", ""),
            ("alpha-nl", "Alpha NL", "nl", "alpha", "/nl"),
            ("alpha-be", "Alpha BE", "nl-BE", "alpha", "/nl/be"),
            ("beta-en", "Beta EN", "en", "beta", "/shop"),
        ]
    );
    let alpha = registry.group("alpha").expect("alpha");
    assert_eq!(alpha.sites().len(), 3);
    assert_eq!(
        registry.group_of("alpha-be").map(SiteGroup::handle),
        Some("alpha")
    );
    assert_eq!(
        registry.group_of("beta-en").map(SiteGroup::handle),
        Some("beta")
    );
    assert!(registry.group("gamma").is_none());
    assert!(registry.site("gamma-en").is_none());
    assert!(registry.group_of("gamma-en").is_none());
    assert_eq!(registry.admin_origin(), "https://admin.test");
    assert_eq!(registry.admin_host_key(), "admin.test");
    let beta = registry.site("beta-en").expect("beta-en");
    assert_eq!(beta.url_path("/a"), "/shop/a");
    assert_eq!(beta.url("/"), "https://beta.test:8443/shop/");
}

#[laravel::test]
async fn the_boot_message_lists_every_site_error_as_code_and_text() {
    let failure = Hosts::new()
        .changed(|schema| schema.site("alpha-nl").locale = Some("nederlands".to_owned()))
        .unset("OXLEAF_SITE_ALPHA_NL_URL")
        .unset("OXLEAF_SITE_BETA_EN_URL")
        .builder()
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    let start = failure
        .message
        .find("oxleaf: ")
        .unwrap_or_else(|| panic!("no `oxleaf: ` in {}", failure.message));
    let lines: Vec<&str> = failure.message[start..].lines().collect();
    assert_eq!(lines.len(), 4, "{}", failure.message);
    assert!(
        lines[1].starts_with("site.locale_invalid: "),
        "{}",
        lines[1]
    );
    assert!(lines[2].starts_with("site.url_missing: "), "{}", lines[2]);
    assert!(
        lines[2].contains("OXLEAF_SITE_ALPHA_NL_URL"),
        "{}",
        lines[2]
    );
    assert!(lines[3].starts_with("site.url_missing: "), "{}", lines[3]);
    assert!(lines[3].contains("OXLEAF_SITE_BETA_EN_URL"), "{}", lines[3]);
    for (line, error) in lines[1..].iter().zip(&failure.site_errors) {
        assert_eq!(*line, error.to_string());
    }
    assert!(
        failure.schema_errors.is_empty(),
        "{:?}",
        failure.schema_errors
    );
}

#[laravel::test]
async fn the_site_check_comes_after_the_schema_check() {
    // An invalid content model and an invalid site at once: check 2 stops the boot.
    let failure = TestApp::builder()
        .configure(|ox| {
            ox.content_type::<crate::schemas::kitchen_shelf::Kitchen>();
            ox.site_group("main", |group| {
                group.site("main-en", |site| site.locale("english"));
            });
        })
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(!failure.schema_errors.is_empty(), "{}", failure.message);
    assert!(failure.site_errors.is_empty(), "{:?}", failure.site_errors);
    assert!(!failure.message.contains("site."), "{}", failure.message);
}

#[laravel::test]
async fn the_environment_check_comes_before_the_site_check() {
    let failure = Hosts::new()
        .unset("OXLEAF_SITE_ALPHA_NL_URL")
        .except("OXLEAF_TEST_NOW", "yesterday")
        .builder()
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(
        failure.message.contains(
            "`OXLEAF_TEST_NOW` is set to `yesterday`, which is invalid: it isn't an RFC 3339 UTC time"
        ),
        "{}",
        failure.message
    );
    assert!(failure.site_errors.is_empty(), "{:?}", failure.site_errors);
}

#[laravel::test]
async fn a_handle_that_is_invalid_reads_no_variable_and_gets_no_address() {
    // `Beta_EN` is invalid: no url error for it, although its variable is unset. A site group
    // with an invalid handle is reported too, before its sites.
    let errors = Hosts::new()
        .changed(|schema| {
            schema.group("beta").handle = "Beta".to_owned();
            schema.site("beta-en").handle = "Beta_EN".to_owned();
        })
        .unset("OXLEAF_SITE_BETA_EN_URL")
        .boot_failure()
        .await;

    let listed: Vec<(&str, Option<&str>, Option<&str>)> = errors
        .iter()
        .map(|error| {
            (
                error.code,
                error.site_group.as_deref(),
                error.site.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("site.handle_invalid", Some("Beta"), None),
            ("site.handle_invalid", None, Some("Beta_EN")),
        ]
    );
}

#[laravel::test]
async fn an_invalid_prefix_or_origin_is_not_checked_for_reservation_or_address() {
    // alpha-nl's prefix is invalid and beta-en's origin is missing: neither gets a
    // `site.prefix_reserved` or `site.address_duplicate`, though both would clash.
    let errors = Hosts::new()
        .changed(|schema| {
            schema.site("alpha-nl").prefix = Some("/Up".to_owned());
            schema.site("beta-en").prefix = Some("/up".to_owned());
        })
        .unset("OXLEAF_SITE_BETA_EN_URL")
        .boot_failure()
        .await;

    let listed: Vec<(&str, Option<&str>)> = errors
        .iter()
        .map(|error| (error.code, error.site.as_deref()))
        .collect();
    assert_eq!(
        listed,
        [
            ("site.prefix_invalid", Some("alpha-nl")),
            ("site.url_missing", Some("beta-en")),
        ]
    );
}

#[laravel::test]
async fn app_url_is_the_admin_origin_with_its_path_ignored_and_must_be_an_origin() {
    let registry = Hosts::new()
        .unset("OXLEAF_ADMIN_URL")
        .except("APP_URL", "https://App.Test/base/")
        .registry()
        .await;
    assert_eq!(registry.admin_origin(), "https://app.test");
    assert_eq!(registry.admin_host_key(), "app.test");

    let errors = Hosts::new()
        .unset("OXLEAF_ADMIN_URL")
        .except("APP_URL", "ftp://app.test")
        .boot_failure()
        .await;
    let error = only(errors);
    assert_eq!(error.code, "site.admin_url_invalid");
    assert_eq!(error.variable.as_deref(), Some("APP_URL"));
}

#[laravel::test]
async fn the_kit_gives_every_site_a_default_origin_by_group() {
    let app = TestApp::builder()
        .configure(|ox: &mut Oxleaf| {
            ox.site_group("first", |group| {
                group
                    .site("first-en", |site| site.locale("en"))
                    .site("first-nl", |site| site.locale("nl").prefix("/nl"));
            });
            ox.site_group("second", |group| {
                group.site("second-en", |site| site.locale("en"));
            });
            ox.site_group("third", |group| {
                group.site("third-en", |site| site.locale("en"));
            });
            crate::schemas::admin_role(ox);
        })
        .build()
        .await;

    let registry = app.resolve::<SiteRegistry>();
    let origins: Vec<(&str, &str)> = registry
        .sites()
        .map(|site| (site.handle(), site.origin()))
        .collect();
    assert_eq!(
        origins,
        [
            ("first-en", "http://localhost:8000"),
            ("first-nl", "http://localhost:8000"),
            ("second-en", "http://group1.localhost:8000"),
            ("third-en", "http://group2.localhost:8000"),
        ]
    );
    // The kit's admin origin.
    assert_eq!(registry.admin_origin(), "http://localhost:8000");
}

#[laravel::test]
async fn a_site_variable_the_test_sets_is_used_and_an_empty_one_is_unset() {
    let configure = |ox: &mut Oxleaf| {
        ox.site_group("first", |group| {
            group
                .site("first-en", |site| site.locale("en"))
                .site("first-nl", |site| site.locale("nl").prefix("/nl"));
        });
        crate::schemas::admin_role(ox);
    };

    let app = TestApp::builder()
        .configure(configure)
        .env("OXLEAF_SITE_FIRST_NL_URL", "https://nl.first.test")
        .build()
        .await;
    let registry = app.resolve::<SiteRegistry>();
    assert_eq!(
        registry.site("first-nl").map(Site::origin),
        Some("https://nl.first.test")
    );
    assert_eq!(
        registry.site("first-en").map(Site::origin),
        Some("http://localhost:8000")
    );

    let failure = TestApp::builder()
        .configure(configure)
        .env("OXLEAF_SITE_FIRST_NL_URL", "")
        .try_build()
        .await
        .err()
        .expect("the app does not boot");
    let error = only(failure.site_errors);
    assert_eq!(error.code, "site.url_missing");
    assert_eq!(error.site.as_deref(), Some("first-nl"));
}

#[laravel::test]
async fn a_loaded_description_with_mixed_routability_stops_the_boot() {
    // The derive refuses a routable child of a non-routable type; a loaded description can hold
    // one. `brand` (non-routable) is changed to allow `product` (routable).
    let mut builder = TestApp::builder().configure(shape::configure);
    for (variable, origin) in shape::SITE_ORIGINS {
        builder = builder.env(variable, origin);
    }
    let app = builder.build().await;
    let mut description: Value =
        serde_json::from_str(&app.resolve::<SchemaDescription>().to_json()).expect("JSON");
    let brand = description["content_types"]
        .as_array_mut()
        .expect("content types")
        .iter_mut()
        .find(|content_type| content_type["handle"] == "brand")
        .expect("brand");
    brand["children"]
        .as_array_mut()
        .expect("children")
        .push(Value::from("product"));
    let json = serde_json::to_string_pretty(&description).expect("JSON") + "\n";

    let mut builder = TestApp::builder().configure(move |ox| {
        ox.load_description(&json);
        shape::configure_sites(ox);
    });
    for (variable, origin) in shape::SITE_ORIGINS {
        builder = builder.env(variable, origin);
    }
    let failure = builder
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(
        failure.schema_errors.is_empty(),
        "{:?}",
        failure.schema_errors
    );
    let error = only(failure.site_errors);
    assert_eq!(error.code, "tree.mixed_routability");
    assert!(
        error.message.contains("product") && error.message.contains("brand"),
        "{}",
        error.message
    );
    assert_eq!(
        (error.site_group, error.site, error.variable),
        (None, None, None)
    );
}

#[laravel::test]
async fn ac_msite_26_schema_describe_carries_the_registry_in_its_json_form() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let registry = app.resolve::<SiteRegistry>();

    let view = app
        .as_user("ada")
        .read_json("schema_describe", serde_json::json!({}))
        .await
        .expect("any principal may describe the schema");

    let groups = view["site_groups"].as_array().expect("site_groups");
    let handles: Vec<&str> = groups
        .iter()
        .map(|group| group["handle"].as_str().expect("a handle"))
        .collect();
    assert_eq!(handles, ["demo", "brand-b"]);
    let demo = &groups[0];
    assert_eq!(demo["name"], "Oxleaf Demo");
    let sites = demo["sites"].as_array().expect("sites");
    assert_eq!(sites.len(), 2);
    let nl = &sites[1];
    let keys: Vec<&str> = nl
        .as_object()
        .expect("a site object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "handle",
            "name",
            "locale",
            "origin",
            "prefix",
            "url",
            "can",
            "capabilities"
        ]
    );
    let origin = registry.site("demo-nl").expect("demo-nl").origin();
    assert_eq!(nl["handle"], "demo-nl");
    assert_eq!(nl["name"], "Nederlands");
    assert_eq!(nl["locale"], "nl");
    assert_eq!(nl["origin"], origin);
    assert_eq!(nl["prefix"], "/nl");
    assert_eq!(nl["url"], format!("{origin}/nl/"));
    assert_eq!(
        sites[0]["url"],
        format!("{}/", registry.site("demo-en").expect("demo-en").origin())
    );
    assert_eq!(sites[0]["prefix"], "");
}

#[laravel::test]
async fn ac_msite_27_no_operation_adds_changes_or_removes_a_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<oxleaf::action::ActionRegistry>();
    let reads = app.resolve::<oxleaf::action::ReadRegistry>();

    let names: Vec<&str> = actions
        .all()
        .iter()
        .map(|entry| entry.meta.wire_name)
        .chain(reads.all().iter().map(|entry| entry.meta.name))
        .collect();

    // The registries hold the actions and reads built so far, so the check cannot pass empty.
    assert!(names.contains(&"user_update"), "{names:?}");
    assert!(names.contains(&"schema_describe"), "{names:?}");
    let site_operations: Vec<&&str> = names
        .iter()
        .filter(|name| name.starts_with("site_") || name.starts_with("site_group_"))
        .collect();
    assert!(site_operations.is_empty(), "{site_operations:?}");
}

#[laravel::test]
async fn ac_msite_29_a_console_command_does_not_run_without_a_site_url() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let work = app.asset_root().join("work");
    std::fs::create_dir_all(&work).expect("created");

    let output = app
        .bin("starter")
        .current_dir(&work)
        .unset("OXLEAF_SITE_DEMO_NL_URL")
        .args(&["oxleaf:types"])
        .run()
        .await;

    assert_ne!(output.exit_code, 0, "{output:?}");
    assert!(output.stderr.contains("site.url_missing"), "{output:?}");
    assert!(
        output.stderr.contains("OXLEAF_SITE_DEMO_NL_URL"),
        "{output:?}"
    );
    let left: Vec<_> = std::fs::read_dir(&work)
        .expect("listed")
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[laravel::test]
async fn ac_msite_28_one_schema_users_and_asset_library_serve_both_site_groups() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");
    let hero = app.id("asset.heroMountains").to_string();

    let one = ada
        .dispatch_json(
            "leaf_create",
            serde_json::json!({
                "site": "demo-en", "content_type": "page",
                "parent": app.id("leaf.home").to_string(),
                "fields": { "title": "Shared one" },
            }),
        )
        .await
        .expect("ada creates a page on demo-en");
    let two = ada
        .dispatch_json(
            "leaf_create",
            serde_json::json!({
                "site": "brand-b-en", "content_type": "page",
                "parent": app.id("leaf.bHome").to_string(),
                "fields": {
                    "title": "Shared two",
                    "blocks": [ { "_type": "hero", "heading": "Shared", "image": hero } ],
                },
            }),
        )
        .await
        .expect("ada creates a page with the hero image on brand-b-en");

    for (created, site) in [(&one, "demo-en"), (&two, "brand-b-en")] {
        let leaf = ada
            .read_json(
                "leaf_get",
                serde_json::json!({ "leaf": created["leaf"], "site": site }),
            )
            .await
            .expect("ada reads the new leaf");
        assert_eq!(leaf["content_type"], "page", "{leaf:#}");
    }
    let page = ada
        .read_json("audit_list", serde_json::json!({}))
        .await
        .expect("ada holds audit.view");
    let ada_id = app.id("user.ada").to_string();
    for entry in &page["items"].as_array().expect("items")[..2] {
        assert_eq!(entry["code"], "created", "{entry:#}");
        assert_eq!(entry["actor"]["kind"], "user");
        assert_eq!(entry["actor"]["user"], ada_id.as_str());
    }
}

#[laravel::test]
async fn an_images_only_field_refuses_a_document_asset() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .dispatch_json(
            "leaf_create",
            serde_json::json!({
                "site": "brand-b-en", "content_type": "page",
                "parent": app.id("leaf.bHome").to_string(),
                "fields": {
                    "title": "Price list",
                    "blocks": [ {
                        "_uid": "7d3f0c52-1b6e-4f7a-9c0d-2e5b8a4f6c11",
                        "_type": "hero", "heading": "Prices",
                        "image": app.id("asset.priceList").to_string(),
                    } ],
                },
            }),
        )
        .await
        .expect_err("a PDF in an images-only field");

    let json = error.to_json();
    assert_eq!(json["error"]["kind"], "validation_failed", "{json:#}");
    assert!(
        json["error"]["problems"]
            .as_array()
            .expect("problems")
            .iter()
            .any(|problem| problem["key"] == "validation.assetType"),
        "{json:#}"
    );
}

#[laravel::test]
async fn ac_msite_30_a_site_follows_another_site_of_its_group() {
    let registry = Hosts::new()
        .changed(|schema| schema.site("alpha-nl").follows = Some("alpha-en".to_owned()))
        .registry()
        .await;

    let nl = registry.site("alpha-nl").expect("alpha-nl");
    assert_eq!(nl.follows(), Some("alpha-en"));
    for handle in ["alpha-en", "alpha-be"] {
        assert_eq!(
            registry.site(handle).expect("the site").follows(),
            None,
            "{handle}"
        );
    }
    let followers: Vec<&str> = registry
        .followers("alpha-en")
        .into_iter()
        .map(|site| site.handle())
        .collect();
    assert_eq!(followers, ["alpha-nl"]);
}

#[laravel::test]
async fn ac_msite_31_a_site_follows_one_other_site_of_its_group_that_follows_none() {
    for (followed, code) in [
        ("no-such-site", "site.follows_unknown"),
        ("beta-en", "site.follows_other_group"),
        ("alpha-nl", "site.follows_self"),
    ] {
        let errors = Hosts::new()
            .changed(|schema| schema.site("alpha-nl").follows = Some(followed.to_owned()))
            .boot_failure()
            .await;
        let error = only(errors);
        assert_eq!(error.code, code, "{followed}");
        assert_eq!(error.site.as_deref(), Some("alpha-nl"), "{followed}");
    }

    let errors = Hosts::new()
        .changed(|schema| {
            schema.site("alpha-nl").follows = Some("alpha-en".to_owned());
            schema.site("alpha-be").follows = Some("alpha-nl".to_owned());
        })
        .boot_failure()
        .await;
    let error = only(errors);
    assert_eq!(error.code, "site.follows_chain");
    assert_eq!(error.site.as_deref(), Some("alpha-be"));
    assert!(error.message.contains("alpha-nl"), "{}", error.message);
}

#[laravel::test]
async fn ac_msite_32_schema_describe_names_the_followed_site_directly_after_url() {
    let following = crate::follow::ux_following().await;
    let plain = TestApp::fixture(Fixture::Ux).await;

    let sites = |view: &serde_json::Value| -> Vec<serde_json::Value> {
        view["site_groups"]
            .as_array()
            .expect("site_groups")
            .iter()
            .flat_map(|group| group["sites"].as_array().expect("sites").clone())
            .collect()
    };
    let view = following
        .as_user("ada")
        .read_json("schema_describe", serde_json::json!({}))
        .await
        .expect("ada describes the schema");
    for site in sites(&view) {
        let keys: Vec<&str> = site
            .as_object()
            .expect("a site object")
            .keys()
            .map(String::as_str)
            .collect();
        if site["handle"] == "demo-nl" {
            assert_eq!(site["follows"], "demo-en");
            let url = keys.iter().position(|key| *key == "url").expect("url");
            assert_eq!(keys[url + 1], "follows", "{keys:?}");
        } else {
            assert!(!keys.contains(&"follows"), "{site:#}");
        }
    }
    let view = plain
        .as_user("ada")
        .read_json("schema_describe", serde_json::json!({}))
        .await
        .expect("ada describes the schema");
    for site in sites(&view) {
        assert!(site.get("follows").is_none(), "{site:#}");
    }
}
