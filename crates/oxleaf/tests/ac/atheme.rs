//! ATHEME: the theme the document handler writes before the first paint.

use oxleaf::auth::{Theme, UpdateAccount};
use oxleaf::testing::{Fixture, TestApp, TestResponse};

use crate::admin_support::boot;

/// The `data-theme` attribute of the document's `html` element.
fn data_theme(response: &TestResponse) -> String {
    let html = response.text();
    let start = html.find("<html").expect("an html element");
    let tag = &html[start..start + html[start..].find('>').expect("the end of the tag")];
    tag.split("data-theme=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("a data-theme attribute")
        .to_owned()
}

/// Whether a header of the response names the colour scheme hint.
fn names_the_hint(response: &TestResponse, header: &str) -> bool {
    response.header(header).is_some_and(|value| {
        value.split(',').any(|part| {
            part.trim()
                .eq_ignore_ascii_case("Sec-CH-Prefers-Color-Scheme")
        })
    })
}

#[laravel::test]
async fn ac_atheme_06_the_document_paints_the_setting_or_the_hinted_scheme() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hint = "sec-ch-prefers-color-scheme";
    let mut responses = Vec::new();

    responses.push(
        app.as_user("ada")
            .request("GET", "/admin/account")
            .header(hint, "dark")
            .send()
            .await,
    );
    responses.push(
        app.as_user("ada")
            .request("GET", "/admin/account")
            .send()
            .await,
    );
    app.as_user("ada")
        .dispatch(UpdateAccount {
            theme: Some(Theme::Dark),
            ..UpdateAccount::default()
        })
        .await
        .expect("UpdateAccount sets the theme");
    responses.push(
        app.as_user("ada")
            .request("GET", "/admin/account")
            .header(hint, "light")
            .send()
            .await,
    );
    responses.push(
        app.request("GET", "/admin/login")
            .header(hint, "dark")
            .send()
            .await,
    );

    let expected = [
        ("dark", "system"),
        ("light", "system"),
        ("dark", "dark"),
        ("dark", "system"),
    ];
    for (index, (response, (attribute, setting))) in responses.iter().zip(expected).enumerate() {
        assert_eq!(response.status, 200, "request {index}: {}", response.text());
        assert_eq!(
            data_theme(response),
            attribute,
            "request {index}: data-theme"
        );
        assert_eq!(
            boot(response)["theme"],
            setting,
            "request {index}: the boot payload's theme"
        );
        assert!(
            names_the_hint(response, "accept-ch"),
            "request {index}: Accept-CH is {:?}",
            response.header("accept-ch")
        );
        assert!(
            names_the_hint(response, "vary"),
            "request {index}: Vary is {:?}",
            response.header("vary")
        );
    }
}
