//! SCHEMA: the starter kit's content model as the schema description shows it.

use crate::support::{by_handle, description, handles, starter};

#[laravel::test]
async fn ac_schema_53_the_starter_declares_its_content_types_and_the_seo_group() {
    let app = starter().await;

    let schema = description(&app);

    let types = handles(&schema["content_types"]);
    for handle in ["page", "article", "category", "menu", "settings"] {
        assert!(types.iter().any(|t| t == handle), "{handle} in {types:?}");
    }
    assert!(
        handles(&schema["groups"]).iter().any(|g| g == "seo"),
        "{}",
        schema["groups"]
    );
    let page = by_handle(&schema["content_types"], "page");
    assert!(
        page["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .any(|field| field["type"] == "blocks"),
        "{page}"
    );
    for handle in ["menu", "settings"] {
        assert_eq!(
            by_handle(&schema["content_types"], handle)["routable"],
            false,
            "{handle}"
        );
    }
    for handle in ["page", "article", "category"] {
        assert_eq!(
            by_handle(&schema["content_types"], handle)["routable"],
            true,
            "{handle}"
        );
    }
}
