//! SCHEMA: the content model of site C as the description holds it.

use std::collections::BTreeSet;

use oxleaf::schema::SchemaDescription;

use crate::support::{FIELD_TYPES, fields, site_c};

#[laravel::test]
async fn ac_schema_52_site_c_boots_with_its_shape_and_its_description_reads_back() {
    let app = site_c().await;

    let description = app.resolve::<SchemaDescription>();
    let json = description.to_value();

    assert!(description.content_types().len() >= 15);
    assert!(description.blocks().len() >= 20);
    let all = fields(&json);
    let types: BTreeSet<&str> = all.iter().map(|(_, _, kind)| kind.as_str()).collect();
    for kind in ["list", "relation", "asset"] {
        assert!(types.contains(kind), "no field of type {kind}");
    }
    assert!(
        all.iter()
            .any(|(owner, _, kind)| owner.starts_with("blocks.") && kind == "blocks"),
        "no block has a field of type blocks"
    );
    assert!(
        description
            .content_types()
            .iter()
            .any(|content_type| !content_type.routable),
        "no content type is non-routable"
    );
    for (owner, field, kind) in &all {
        assert!(
            FIELD_TYPES.contains(&kind.as_str()),
            "{owner}.{field} has the type {kind}"
        );
    }
    let read = SchemaDescription::from_json(&description.to_json()).expect("the JSON reads back");
    assert_eq!(read.to_json(), description.to_json());
}
