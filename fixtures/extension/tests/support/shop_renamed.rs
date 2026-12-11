//! The test extension `ShopRenamed`: `Shop` with the resource label "Items".

use oxleaf::prelude::*;

/// `Shop` with the resource label "Items" / "Items".
pub(crate) struct ShopRenamed;

impl Extension for ShopRenamed {
    const NAMESPACE: &'static str = "shop";
    const VERSION: &'static str = "0.1.0";

    fn label() -> Label {
        fixture_extension::Shop::label()
    }

    fn register(ext: &mut ExtensionBuilder) {
        fixture_extension::register(ext, ("Items", "Items").into());
    }
}
