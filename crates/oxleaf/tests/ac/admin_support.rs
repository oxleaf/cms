//! Requests to the admin's routes and the page state of its shell documents.

use oxleaf::testing::{FIXTURE_PASSWORD, TestApp, TestResponse};
use serde_json::Value;

/// The UUID of a symbolic name of the seed, as text.
pub(crate) fn id(app: &TestApp, name: &str) -> String {
    app.id(name).to_string()
}

/// A JSON POST to the admin as a fixture user (with the session cookie and the admin origin), or
/// without a session when `user` is `None`.
pub(crate) async fn post(
    app: &TestApp,
    user: Option<&str>,
    path: &str,
    body: Value,
) -> TestResponse {
    match user {
        Some(user) => {
            app.as_user(user)
                .request("POST", path)
                .json(body)
                .send()
                .await
        }
        None => app.request("POST", path).json(body).send().await,
    }
}

/// A document request as a fixture user, or without a session.
pub(crate) async fn get(app: &TestApp, user: Option<&str>, path: &str) -> TestResponse {
    match user {
        Some(user) => app.as_user(user).request("GET", path).send().await,
        None => app.request("GET", path).send().await,
    }
}

/// The `error.kind` of a JSON error answer.
pub(crate) fn kind(response: &TestResponse) -> String {
    response.json()["error"]["kind"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The boot payload of a shell document.
pub(crate) fn boot(response: &TestResponse) -> Value {
    let html = response.text();
    let marker = "<script type=\"application/json\" id=\"oxleaf-boot\">";
    let start = html
        .find(marker)
        .unwrap_or_else(|| panic!("no boot payload in: {html}"))
        + marker.len();
    let end = html[start..]
        .find("</script>")
        .expect("the end of the boot payload")
        + start;
    serde_json::from_str(&html[start..end]).expect("the boot payload is JSON")
}

/// The page state of a shell document.
pub(crate) fn page(response: &TestResponse) -> Value {
    boot(response)["page"].clone()
}

/// The `Cookie` value of a session that `oxleaf::auth::sign_in` starts for a fixture user.
pub(crate) async fn signed_in_cookie(app: &TestApp, email: &str) -> String {
    let email = email.to_owned();
    let started = app
        .scope(async move || {
            oxleaf::auth::sign_in(oxleaf::auth::SignIn {
                email,
                password: laravel::hash::Password::from(FIXTURE_PASSWORD),
            })
            .await
        })
        .await
        .expect("the user signs in");
    started
        .cookie
        .split(';')
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The `leaf_get` output of a leaf on a site, as `ada`.
pub(crate) async fn leaf(app: &TestApp, name: &str, site: &str) -> Value {
    app.as_user("ada")
        .read_json(
            "leaf_get",
            serde_json::json!({ "leaf": id(app, name), "site": site }),
        )
        .await
        .expect("leaf_get")
}

/// Every value of the attribute `name` of the elements with this tag, in document order.
pub(crate) fn attributes(html: &str, tag: &str, name: &str) -> Vec<String> {
    let mut found = Vec::new();
    let open = format!("<{tag} ");
    for (start, _) in html.match_indices(&open) {
        let end = html[start..]
            .find('>')
            .map_or(html.len(), |end| start + end);
        let element = &html[start..end];
        let key = format!("{name}=\"");
        if let Some(position) = element.find(&key) {
            let value = &element[position + key.len()..];
            found.push(value[..value.find('"').unwrap_or(value.len())].to_owned());
        }
    }
    found
}

/// The elements with this tag, each as its opening tag's text.
pub(crate) fn elements<'a>(html: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}");
    html.match_indices(&open)
        .filter(|(start, _)| {
            html[start + open.len()..]
                .chars()
                .next()
                .is_some_and(|next| next == ' ' || next == '>')
        })
        .map(|(start, _)| {
            let end = html[start..]
                .find('>')
                .map_or(html.len(), |end| start + end + 1);
            &html[start..end]
        })
        .collect()
}
