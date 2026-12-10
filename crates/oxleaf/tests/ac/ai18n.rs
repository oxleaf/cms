//! AI18N: the admin language the document handler chooses.

use oxleaf::testing::{Db, Fixture, TestApp, TestResponse};

use crate::admin_support::boot;

/// The `lang` attribute of the document's `html` element.
fn html_lang(response: &TestResponse) -> String {
    let html = response.text();
    let start = html.find("<html").expect("an html element");
    let tag = &html[start..start + html[start..].find('>').expect("the end of the tag")];
    let value = tag
        .split("lang=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("a lang attribute");
    value.to_owned()
}

#[laravel::test]
async fn ac_ai18n_13_the_document_speaks_the_session_language_or_the_browser_one() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;

    let mut seen = Vec::new();
    for header in [
        Some("nl-NL,nl;q=0.9,en;q=0.8"),
        Some("en-US,en;q=0.9,nl;q=0.8"),
        Some("de, nl;q=0.5"),
        None,
    ] {
        let request = app.request("GET", "/admin/login");
        let response = match header {
            Some(value) => request.header("accept-language", value).send().await,
            None => request.send().await,
        };
        assert_eq!(response.status, 200, "{}", response.text());
        seen.push((html_lang(&response), boot(&response)["language"].clone()));
    }
    for (user, header) in [("tess", "en"), ("ada", "nl")] {
        let response = app
            .as_user(user)
            .request("GET", "/admin/account")
            .header("accept-language", header)
            .send()
            .await;
        assert_eq!(response.status, 200, "{user}: {}", response.text());
        seen.push((html_lang(&response), boot(&response)["language"].clone()));
    }

    let expected = ["nl", "en", "nl", "en", "nl", "en"];
    assert_eq!(seen.len(), expected.len());
    for (index, ((lang, language), want)) in seen.iter().zip(expected).enumerate() {
        assert_eq!(lang, want, "request {index}: <html lang>");
        assert_eq!(
            language, want,
            "request {index}: the boot payload's language"
        );
    }
}
