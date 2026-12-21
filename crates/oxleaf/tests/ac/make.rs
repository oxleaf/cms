//! Developer scaffolding in starter and custom layouts.

use std::fs;

#[cfg(any(feature = "minijinja", feature = "inertia"))]
use oxleaf::testing::TestApp;
use serde_json::json;

use crate::cli::one_json_line;
use crate::schemas::harness_mini;

#[laravel::test]
async fn ac_make_01_starter_preview_keeps_automatic_wiring() {
    let app = harness_mini::builder().build().await;
    let root = &app.app().config().app.base_path;
    for (path, text) in [
        ("src/content/mod.rs", "mod page;\npub use page::Page;\n"),
        ("src/content/page.rs", "#[content_type(children(Page))]\n"),
        ("src/oxleaf.rs", "    ox.content_type::<Page>();\n"),
        ("resources/js/pages/Page.vue", "<template />"),
    ] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let output = app
        .command(&[
            "oxleaf:make:content-type",
            "NewsItem",
            "--dry-run",
            "--json",
        ])
        .await;
    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(
        one_json_line(&output.stdout),
        json!({
            "dry_run": true,
            "files": ["src/content/news_item.rs", "src/content/mod.rs", "src/content/page.rs",
                "src/oxleaf.rs", "resources/js/pages/NewsItem.vue", "database/oxleaf-schema.json",
                "resources/js/types/oxleaf.d.ts"]
        })
    );
}

#[cfg(feature = "minijinja")]
async fn custom_site() -> TestApp {
    let app = TestApp::builder()
        .configure(|ox| {
            harness_mini::configure(ox);
            ox.renderer(oxleaf::render::minijinja::renderer());
        })
        .views(&[("note.html", "{{ fields.title }}")])
        .build()
        .await;
    let content = app.app().config().app.base_path.join("src/content");
    fs::create_dir_all(&content).unwrap();
    fs::write(content.join("mod.rs"), "mod note;\n").unwrap();
    app
}

#[cfg(feature = "minijinja")]
#[laravel::test]
async fn ac_make_02_standalone_writes_a_self_contained_model_and_view() {
    let app = custom_site().await;
    let root = &app.app().config().app.base_path;
    let automatic = app.command(&["oxleaf:make:content-type", "NewsItem"]).await;
    assert_eq!(automatic.exit_code, 10, "{automatic:?}");
    assert!(automatic.stderr.contains("--standalone"));
    let output = app
        .command(&["oxleaf:make:content-type", "NewsItem", "--standalone"])
        .await;
    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(output.stdout.contains("ox.content_type::<NewsItem>();"));
    let model = fs::read_to_string(root.join("src/content/news_item.rs")).unwrap();
    assert!(model.contains("#[derive(ContentType)]"));
    assert!(model.contains("pub struct NewsItem"));
    assert!(!model.contains("PageBlock"));
    let view = fs::read_to_string(root.join("resources/views/news-item.html")).unwrap();
    assert!(view.contains("{{ fields.title }}"));
    assert!(!view.contains("fields.blocks"));
    assert_eq!(
        fs::read_to_string(root.join("src/content/mod.rs")).unwrap(),
        "mod note;\n"
    );
    assert!(!root.join("database/oxleaf-schema.json").exists());
    assert!(!root.join("src/oxleaf.rs").exists());
}

#[cfg(feature = "minijinja")]
#[laravel::test]
async fn ac_make_03_preview_and_json_report_the_same_files_and_steps_as_the_write() {
    let app = custom_site().await;
    let root = &app.app().config().app.base_path;
    let mut args = vec![
        "oxleaf:make:block",
        "PromoCard",
        "--standalone",
        "--dry-run",
    ];
    let text = app.command(&args).await;
    assert_eq!(text.exit_code, 0, "{text:?}");
    args.push("--json");
    let preview = app.command(&args).await;
    assert_eq!(preview.exit_code, 0, "{preview:?}");
    let mut plan = one_json_line(&preview.stdout);
    assert_eq!(plan["dry_run"], true);
    let paths = [
        "src/content/promo_card.rs",
        "resources/views/blocks/promo-card.html",
    ];
    assert_eq!(plan["files"], json!(paths));
    for path in paths {
        assert!(text.stdout.contains(&format!("Would write {path}")));
        assert!(!root.join(path).exists());
    }
    for step in plan["manual_steps"].as_array().unwrap() {
        assert!(text.stdout.contains(step.as_str().unwrap()));
    }
    assert!(text.stdout.contains("mod promo_card;"));
    assert!(text.stdout.contains("PromoCard(PromoCard)"));
    assert!(text.stdout.contains("oxleaf:schema:snapshot"));
    assert!(!text.stdout.contains("oxleaf:types"));
    args.remove(3);
    let applied = app.command(&args).await;
    assert_eq!(applied.exit_code, 0, "{applied:?}");
    plan["dry_run"] = json!(false);
    assert_eq!(one_json_line(&applied.stdout), plan);
    assert!(
        fs::read_to_string(root.join(paths[0]))
            .unwrap()
            .contains("pub struct PromoCard")
    );
    assert!(
        fs::read_to_string(root.join(paths[1]))
            .unwrap()
            .contains("block.body")
    );
}

#[cfg(feature = "minijinja")]
#[laravel::test]
async fn ac_make_04_neither_target_can_be_overwritten() {
    let app = custom_site().await;
    let root = &app.app().config().app.base_path;
    let args = [
        "oxleaf:make:content-type",
        "NewsItem",
        "--standalone",
        "--json",
    ];
    let model = root.join("src/content/news_item.rs");
    let view = root.join("resources/views/news-item.html");
    assert_eq!(app.command(&args).await.exit_code, 0);
    fs::write(&model, "custom model").unwrap();
    fs::write(&view, "custom view").unwrap();
    let duplicate = app.command(&args).await;
    assert_eq!(duplicate.exit_code, 10, "{duplicate:?}");
    assert_eq!(
        one_json_line(&duplicate.stdout)["error"],
        "src/content/news_item.rs already exists. Choose a different name."
    );
    assert_eq!(fs::read_to_string(&model).unwrap(), "custom model");
    assert_eq!(fs::read_to_string(&view).unwrap(), "custom view");

    fs::remove_file(&model).unwrap();
    let collision = app.command(&args).await;
    assert_eq!(collision.exit_code, 10, "{collision:?}");
    assert_eq!(
        one_json_line(&collision.stdout)["error"],
        "resources/views/news-item.html already exists. Choose a different name."
    );
    assert_eq!(fs::read_to_string(&view).unwrap(), "custom view");
    assert!(!model.exists());
}

#[cfg(feature = "inertia")]
#[laravel::test]
async fn ac_make_05_component_apps_use_their_frontend_without_a_starter_page_or_map() {
    let app = TestApp::builder()
        .configure(|ox| {
            harness_mini::configure(ox);
            ox.renderer(oxleaf::render::inertia::renderer());
        })
        .build()
        .await;
    let root = &app.app().config().app.base_path;
    for (framework, extension, name, page, handle) in [
        ("vue", "vue", "PromoCard", "NewsItem", "news-item"),
        ("react", "tsx", "NewsCard", "EventPage", "event-page"),
    ] {
        fs::write(
            root.join("package.json"),
            json!({"dependencies": {(framework): "*"}}).to_string(),
        )
        .unwrap();
        let output = app
            .command(&["oxleaf:make:block", name, "--standalone", "--json"])
            .await;
        assert_eq!(output.exit_code, 0, "{output:?}");
        let report = one_json_line(&output.stdout);
        let path = format!("resources/js/blocks/{name}.{extension}");
        assert_eq!(report["files"][1], path);
        assert!(
            fs::read_to_string(root.join(path))
                .unwrap()
                .contains(&format!("@oxleaf/{framework}"))
        );
        let steps = report["manual_steps"].to_string();
        assert!(steps.contains("block maps"));
        assert!(steps.contains("oxleaf:types"));
        let output = app
            .command(&["oxleaf:make:content-type", page, "--standalone"])
            .await;
        assert_eq!(output.exit_code, 0, "{output:?}");
        let component =
            fs::read_to_string(root.join(format!("resources/js/pages/{page}.{extension}")))
                .unwrap();
        assert!(component.contains(&format!("useLeaf<\"{handle}\">")));
        assert!(!component.contains("fields.blocks"));
        assert!(!root.join("resources/js/blocks.ts").exists());
        assert!(!root.join("resources/js/types/oxleaf.d.ts").exists());
    }
}
