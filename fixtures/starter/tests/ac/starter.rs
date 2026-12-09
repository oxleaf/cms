//! STARTER: the starter kit's registration, its seeder, its generated files and its documents for
//! agents.

use std::path::Path;

use oxleaf::id::LeafId;
use oxleaf::testing::{CommandOutput, TestApp};
use serde_json::{Value, json};

use crate::support::{
    act, by_handle, description, handles, publish_new, starter, starter_dir, starter_file,
    starter_without_users, visit,
};

/// The password the checks give the first administrator: 14 characters.
const PASSWORD: &str = "fourteen-chars";

/// The statistics `oxleaf:storage:stats` prints.
async fn stats(app: &TestApp) -> Value {
    let output = app
        .bin("starter")
        .args(&["oxleaf:storage:stats"])
        .run()
        .await;
    assert_eq!(output.exit_code, 0, "{output:?}");
    serde_json::from_str(output.stdout.trim()).unwrap_or_else(|_| panic!("{output:?}"))
}

/// `migrate --force` and the first administrator, as the README's steps run them.
async fn migrate_and_create_the_administrator(app: &TestApp) {
    let migrated = app.bin("starter").args(&["migrate", "--force"]).run().await;
    assert_eq!(migrated.exit_code, 0, "{migrated:?}");
    let user = app
        .bin("starter")
        .args(&[
            "oxleaf:user",
            "--email",
            "admin@oxleaf.test",
            "--name",
            "Starter Admin",
            "--password-stdin",
        ])
        .stdin(&format!("{PASSWORD}\n"))
        .run()
        .await;
    assert_eq!(user.exit_code, 0, "{user:?}");
}

async fn seed(app: &TestApp) -> CommandOutput {
    app.bin("starter").args(&["db:seed"]).run().await
}

#[laravel::test]
async fn ac_starter_06_the_content_model_of_the_starter_kit() {
    let app = starter().await;

    let schema = description(&app);

    assert_eq!(
        handles(&schema["content_types"]),
        ["article", "category", "menu", "page", "settings"]
    );
    let article = by_handle(&schema["content_types"], "article");
    let fields = article["fields"].as_array().expect("fields");
    let names: Vec<&str> = fields
        .iter()
        .map(|f| f["handle"].as_str().expect("a handle"))
        .collect();
    assert_eq!(
        names,
        [
            "title",
            "summary",
            "published_at",
            "category",
            "hero_image",
            "body",
            "seo"
        ]
    );
    let flagged = |flag: &str| -> Vec<&str> {
        fields
            .iter()
            .filter(|f| f[flag] == true)
            .map(|f| f["handle"].as_str().expect("a handle"))
            .collect()
    };
    assert_eq!(
        flagged("shared"),
        ["published_at", "category", "hero_image"]
    );
    assert_eq!(flagged("indexed"), ["published_at", "category"]);
    let mut blocks = handles(&schema["blocks"]);
    blocks.sort();
    assert_eq!(
        blocks,
        [
            "column", "columns", "cta", "gallery", "hero", "image", "quote", "text"
        ]
    );
    let page = by_handle(&schema["content_types"], "page");
    let mut allowed: Vec<&str> = by_handle(&page["fields"], "blocks")["options"]["blocks"]
        .as_array()
        .expect("allowed blocks")
        .iter()
        .map(|b| b.as_str().expect("a block handle"))
        .collect();
    allowed.sort_unstable();
    assert_eq!(
        allowed,
        [
            "columns", "cta", "gallery", "hero", "image", "quote", "text"
        ]
    );
    let menu = by_handle(&schema["content_types"], "menu");
    assert_eq!(menu["preview"], json!({ "target": "path", "path": "/" }));
    let settings = by_handle(&schema["content_types"], "settings");
    assert_eq!(settings["preview"]["target"], "none");
}

#[laravel::test]
async fn ac_starter_07_sites_panels_roles_and_transforms() {
    let app = starter().await;

    let described = app
        .as_user("ada")
        .read_json("schema_describe", json!({}))
        .await
        .expect("ada reads the schema");
    let roles = app
        .as_user("ada")
        .read_json("role_list", json!({}))
        .await
        .expect("ada reads the roles");

    let groups = described["site_groups"].as_array().expect("site groups");
    assert_eq!(groups.len(), 1, "{groups:?}");
    let main = &groups[0];
    assert_eq!(main["handle"], "main");
    let sites: Vec<(String, String, String)> = main["sites"]
        .as_array()
        .expect("sites")
        .iter()
        .map(|site| {
            (
                site["handle"].as_str().expect("a handle").to_owned(),
                site["locale"].as_str().expect("a locale").to_owned(),
                site["prefix"].as_str().expect("a prefix").to_owned(),
            )
        })
        .collect();
    assert_eq!(
        sites,
        [
            ("en".to_owned(), "en".to_owned(), String::new()),
            ("nl".to_owned(), "nl".to_owned(), "/nl".to_owned()),
        ]
    );
    let panels: Vec<(String, String)> = main["panels"]
        .as_array()
        .expect("panels")
        .iter()
        .map(|panel| {
            (
                panel["handle"].as_str().expect("a handle").to_owned(),
                panel["kind"].as_str().expect("a kind").to_owned(),
            )
        })
        .collect();
    let expected = [
        ("pages", "tree"),
        ("news", "list"),
        ("categories", "list"),
        ("main-menu", "single"),
        ("settings", "single"),
    ]
    .map(|(handle, kind)| (handle.to_owned(), kind.to_owned()));
    assert_eq!(panels, expected);
    assert_eq!(
        handles(&roles["items"]),
        [
            "administrator",
            "publisher",
            "editor",
            "translator",
            "viewer"
        ]
    );
    assert_eq!(
        handles(&described["assets"]["transforms"]),
        ["card", "square", "wide"]
    );
}

#[laravel::test]
async fn ac_starter_10_the_committed_type_file_and_schema_snapshot_are_current() {
    let app = starter().await;

    let types = app
        .bin("starter")
        .current_dir(starter_dir())
        .args(&["oxleaf:types", "--check"])
        .run()
        .await;
    let diff = app
        .bin("starter")
        .current_dir(starter_dir())
        .args(&["oxleaf:schema:diff"])
        .run()
        .await;

    assert_eq!(types.exit_code, 0, "{types:?}");
    assert_eq!(diff.exit_code, 0, "{diff:?}");
}

#[laravel::test]
async fn ac_starter_11_the_seeder_creates_the_demo_content() {
    let app = starter_without_users().await;

    migrate_and_create_the_administrator(&app).await;
    let seeded = seed(&app).await;
    let stats = stats(&app).await;

    assert_eq!(seeded.exit_code, 0, "{seeded:?}");
    assert!(
        seeded
            .stdout
            .contains("Demo content created: 12 leaves, 3 assets."),
        "{seeded:?}"
    );
    assert_eq!(stats["leaves"], 12, "{stats}");
    assert_eq!(stats["leaves_in_trash"], 0, "{stats}");
    assert_eq!(stats["drafts"]["count"], 24, "{stats}");
    assert_eq!(stats["live"]["count"], 24, "{stats}");
}

#[laravel::test]
async fn ac_starter_12_the_seeder_needs_an_administrator() {
    let app = starter_without_users().await;
    let migrated = app.bin("starter").args(&["migrate", "--force"]).run().await;
    assert_eq!(migrated.exit_code, 0, "{migrated:?}");

    let seeded = seed(&app).await;
    let stats = stats(&app).await;

    assert_eq!(seeded.exit_code, 1, "{seeded:?}");
    assert!(
        seeded.stderr.contains("No administrator found"),
        "{seeded:?}"
    );
    assert_eq!(stats["leaves"], 0, "{stats}");
}

#[laravel::test]
async fn ac_starter_13_a_second_seed_changes_nothing() {
    let app = starter_without_users().await;
    migrate_and_create_the_administrator(&app).await;
    let first = seed(&app).await;
    assert_eq!(first.exit_code, 0, "{first:?}");
    let before = stats(&app).await;

    let again = seed(&app).await;
    let after = stats(&app).await;

    assert_eq!(again.exit_code, 0, "{again:?}");
    assert_eq!(
        again.stdout, "Demo content is already present.\n",
        "{again:?}"
    );
    assert_eq!(after["leaves"], 12, "{after}");
    assert_eq!(after["revisions"]["count"], before["revisions"]["count"]);
}

/// The labels of the main menu's items in the props of the home page on `en`.
async fn menu_labels(app: &TestApp) -> Vec<String> {
    let (status, page) = visit(app, "en", "/").await;
    assert_eq!(status, 200, "{page}");
    page["props"]["oxleaf"]["layout"]["main_menu"]["fields"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no menu items: {page}"))
        .iter()
        .map(|item| item["label"].as_str().expect("a label").to_owned())
        .collect()
}

/// The files below `dir` that contain `text`.
fn files_containing(dir: &Path, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display()))
    {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            found.extend(files_containing(&path, text));
        } else if std::fs::read(&path)
            .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(text))
        {
            found.push(path.display().to_string());
        }
    }
    found
}

#[laravel::test]
async fn ac_starter_19_the_menu_is_content() {
    let app = starter().await;
    let home = publish_new(&app, None, "page", None, json!({ "title": "Home" })).await;
    let about = publish_new(
        &app,
        Some(&home),
        "page",
        Some("about"),
        json!({ "title": "About" }),
    )
    .await;
    let item = |uid: &str, label: &str, target: &str| json!({ "_uid": uid, "label": label, "link": { "type": "page", "leaf": target, "text": null } });
    let (first, second) = (LeafId::new().to_string(), LeafId::new().to_string());
    let created = act(
        &app,
        "leaf_create",
        json!({
            "site": "en",
            "content_type": "menu",
            "slug": "main-menu",
            "fields": { "title": "Main menu", "items": [item(&first, "Home", &home), item(&second, "About", &about)] },
        }),
    )
    .await;
    let menu = created["leaf"].as_str().expect("a leaf id").to_owned();
    act(
        &app,
        "leaf_publish",
        json!({ "leaf": menu, "site": "en", "base_version": created["version"] }),
    )
    .await;

    let before = menu_labels(&app).await;
    let updated = act(
        &app,
        "leaf_update",
        json!({
            "leaf": menu,
            "site": "en",
            "base_version": created["version"],
            "fields": { "items": [item(&first, "Home", &home), item(&second, "Company", &about)] },
        }),
    )
    .await;
    act(
        &app,
        "leaf_publish",
        json!({ "leaf": menu, "site": "en", "base_version": updated["version"] }),
    )
    .await;
    let after = menu_labels(&app).await;

    assert_eq!(before, ["Home", "About"]);
    assert_eq!(after, ["Home", "Company"]);
    let mut in_code = files_containing(&starter_file("src"), "Company");
    in_code.extend(files_containing(&starter_file("resources"), "Company"));
    assert!(in_code.is_empty(), "{in_code:?}");
}

#[laravel::test]
async fn ac_starter_20_a_category_lists_its_articles_newest_first() {
    let app = starter().await;
    let home = publish_new(&app, None, "page", None, json!({ "title": "Home" })).await;
    let news = publish_new(
        &app,
        Some(&home),
        "page",
        Some("news"),
        json!({ "title": "News" }),
    )
    .await;
    let categories = publish_new(
        &app,
        Some(&home),
        "page",
        Some("categories"),
        json!({ "title": "Categories" }),
    )
    .await;
    let guides = publish_new(
        &app,
        Some(&categories),
        "category",
        Some("guides"),
        json!({ "title": "Guides" }),
    )
    .await;
    let updates = publish_new(
        &app,
        Some(&categories),
        "category",
        Some("updates"),
        json!({ "title": "Updates" }),
    )
    .await;
    let article = |title: &str, at: &str, category: &str| json!({ "title": title, "published_at": at, "category": category });
    let older = publish_new(
        &app,
        Some(&news),
        "article",
        Some("older"),
        article("Older", "2026-11-20T09:00:00Z", &guides),
    )
    .await;
    let newer = publish_new(
        &app,
        Some(&news),
        "article",
        Some("newer"),
        article("Newer", "2026-11-21T09:00:00Z", &guides),
    )
    .await;
    publish_new(
        &app,
        Some(&news),
        "article",
        Some("elsewhere"),
        article("Elsewhere", "2026-11-22T09:00:00Z", &updates),
    )
    .await;

    let (status, page) = visit(&app, "en", "/categories/guides").await;

    assert_eq!(status, 200, "{page}");
    assert_eq!(page["component"], "Category");
    let ids: Vec<&str> = page["props"]["oxleaf"]["data"]["articles"]
        .as_array()
        .unwrap_or_else(|| panic!("no articles: {page}"))
        .iter()
        .map(|article| article["id"].as_str().expect("an id"))
        .collect();
    assert_eq!(ids, [newer.as_str(), older.as_str()]);
}

/// Every string of `text` that matches `oxleaf:[a-z][a-z0-9:-]*[a-z0-9]`, in order.
fn command_names(text: &str) -> Vec<String> {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == ':' || c == '-';
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("oxleaf:") {
        let tail = &rest[at + "oxleaf:".len()..];
        let run: String = tail.chars().take_while(|c| allowed(*c)).collect();
        let trimmed = run.trim_end_matches([':', '-']);
        if trimmed.len() >= 2 && trimmed.starts_with(|c: char| c.is_ascii_lowercase()) {
            names.push(format!("oxleaf:{trimmed}"));
            rest = &tail[trimmed.len()..];
        } else {
            rest = tail;
        }
    }
    names
}

#[laravel::test]
async fn ac_starter_30_the_agent_documents_name_only_commands_the_catalogue_lists() {
    let app = starter().await;

    let output = app.bin("starter").args(&["oxleaf:catalogue"]).run().await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let catalogue: Value =
        serde_json::from_str(output.stdout.trim()).unwrap_or_else(|_| panic!("{output:?}"));
    let commands: Vec<&str> = catalogue["commands"]
        .as_array()
        .expect("commands")
        .iter()
        .map(|command| command["name"].as_str().expect("a name"))
        .collect();
    let mut unknown = Vec::new();
    let mut named = 0;
    for file in [
        "AGENTS.md",
        ".agents/skills/oxleaf-content/SKILL.md",
        ".agents/skills/oxleaf-vue-site/SKILL.md",
    ] {
        let text = std::fs::read_to_string(starter_file(file))
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        for name in command_names(&text) {
            named += 1;
            if !commands.contains(&name.as_str()) {
                unknown.push(format!("{file}: {name}"));
            }
        }
    }
    assert!(named > 0, "the documents name no command");
    assert!(unknown.is_empty(), "not in the catalogue: {unknown:?}");
}
