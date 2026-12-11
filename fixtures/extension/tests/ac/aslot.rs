//! The shop's leaf slots in `resource_describe`.

use serde_json::json;

use crate::support::{describe, shop};

#[laravel::test]
async fn ac_aslot_01_the_slots_of_resources_the_user_may_see() {
    let app = shop().await;

    let ada = describe(&app, "ada").await;
    let eddie = describe(&app, "eddie").await;

    assert_eq!(
        ada["slots"],
        json!([
            {
                "handle": "shop.variants", "kind": "tab", "label": { "text": "Variants" },
                "content_types": ["article"], "resource": "shop.variants", "leaf_input": "leaf",
                "site_input": null, "limit": null
            },
            {
                "handle": "shop.variant-card", "kind": "card", "label": { "text": "Variants" },
                "content_types": ["page"], "resource": "shop.variants", "leaf_input": "leaf",
                "site_input": null, "limit": 3
            }
        ])
    );
    assert_eq!(eddie["slots"], json!([]));
}
