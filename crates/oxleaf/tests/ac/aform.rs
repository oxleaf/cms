//! AFORM: the admin's forms, the layer below them: the validation and slug vectors that the admin's
//! own checks compare with.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use oxleaf::testing::{Db, Fixture, TestApp};
use serde_json::{Value, json};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn inputs() -> Value {
    let text = std::fs::read_to_string(root().join("admin/tests/vectors/inputs.json"))
        .expect("the committed inputs");
    serde_json::from_str(&text).expect("JSON")
}

/// One expected problem as the AC names it: path, key, tier and arguments.
fn problem(path: &str, key: &str, tier: &str, args: Value) -> Value {
    json!({ "path": path, "key": key, "tier": tier, "args": args })
}

#[laravel::test]
async fn ac_aform_14_the_validation_vectors_hold_the_problems_of_the_validator() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    let out = std::env::temp_dir().join(format!("oxleaf-aform-14-{}", std::process::id()));
    std::fs::create_dir_all(&out).expect("a directory");
    let inputs = root().join("admin/tests/vectors/inputs.json");
    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:admin:contract",
            "--out",
            out.to_str().expect("a path"),
            "--vectors",
            inputs.to_str().expect("a path"),
        ])
        .run()
        .await;
    assert_eq!(output.exit_code, 0, "{}\n{}", output.stdout, output.stderr);
    let file: Value = serde_json::from_slice(
        &std::fs::read(out.join("vectors.gen.json")).expect("vectors.gen.json written"),
    )
    .expect("JSON");
    std::fs::remove_dir_all(&out).expect("removed");

    let hero = app.id("uid.aboutHero");
    let columns = app.id("uid.aboutColumns");
    let summary = problem(
        "summary",
        "validation.maxLength",
        "save",
        json!({ "max": 300 }),
    );
    let title = problem("title", "validation.required", "publish", json!({}));
    let reading = problem(
        "reading_time",
        "validation.intRange",
        "save",
        json!({ "min": 1, "max": 60 }),
    );
    let expected: HashMap<&str, Vec<Value>> = HashMap::from([
        ("V01", vec![summary.clone()]),
        ("V02", vec![reading.clone()]),
        ("V03", vec![reading]),
        (
            "V04",
            vec![problem(
                "author_email",
                "validation.email",
                "save",
                json!({}),
            )],
        ),
        (
            "V05",
            vec![problem(
                "seo.meta_title",
                "validation.maxLength",
                "save",
                json!({ "max": 60 }),
            )],
        ),
        (
            "V06",
            vec![problem(
                &format!("blocks.{hero}.heading"),
                "validation.maxLength",
                "save",
                json!({ "max": 80 }),
            )],
        ),
        (
            "V07",
            vec![problem(
                "category",
                "validation.required",
                "publish",
                json!({}),
            )],
        ),
        (
            "V08",
            vec![problem(
                &format!("blocks.{columns}.columns"),
                "blocks.min",
                "publish",
                json!({ "min": 2, "block": "column" }),
            )],
        ),
        ("V09", vec![]),
        ("V10", vec![title.clone()]),
        ("V11", vec![summary, title]),
    ]);

    let vectors = file["validation"].as_array().expect("validation vectors");
    assert_eq!(vectors.len(), expected.len());
    for vector in vectors {
        let id = vector["id"].as_str().expect("an id");
        let mut got: Vec<Value> = vector["expected"]
            .as_array()
            .expect("expected problems")
            .iter()
            .map(|entry| {
                problem(
                    entry["path"].as_str().expect("a path"),
                    entry["key"].as_str().expect("a key"),
                    entry["tier"].as_str().expect("a tier"),
                    entry["args"].clone(),
                )
            })
            .collect();
        let mut want = expected.get(id).expect("a known vector").clone();
        let order = |value: &Value| value.to_string();
        got.sort_by_key(order);
        want.sort_by_key(order);
        assert_eq!(got, want, "{id}");
    }
}

#[test]
fn ac_aform_26_the_slug_vectors_normalize_as_the_server_does() {
    let expected = [
        ("Hello Oxleaf", "hello-oxleaf"),
        ("Categorieën", "categorieen"),
        ("Release notes 0.1", "release-notes-0-1"),
        ("  Spring -- campaign!  ", "spring-campaign"),
        ("Crème brûlée", "creme-brulee"),
        ("A & B", "a-b"),
    ];
    let inputs = inputs();
    let slugs: Vec<&str> = inputs["slugs"]
        .as_array()
        .expect("slug inputs")
        .iter()
        .map(|value| value.as_str().expect("a string"))
        .collect();
    assert_eq!(
        slugs,
        expected.iter().map(|(input, _)| *input).collect::<Vec<_>>()
    );
    for (input, slug) in expected {
        assert_eq!(oxleaf::site::tree::slugify(input), slug, "{input}");
    }
}
