//! The boot checks of a leaf slot.

use oxleaf::prelude::*;
use oxleaf::testing::{Fixture, TestApp};

use crate::schemas::broken::{
    BrokenWith, SLOT_UNKNOWN_INPUT, SLOT_UNKNOWN_RESOURCE, SLOT_UNKNOWN_TYPE,
};

/// The message of a boot of the UX fixture with `E` that fails.
async fn boot_failure<E: Extension>() -> String {
    TestApp::builder()
        .configure(|ox| {
            oxleaf::testing::ux::configure(ox);
            ox.extension::<E>();
        })
        .seed(Fixture::Ux)
        .try_build()
        .await
        .err()
        .expect("the boot fails")
        .message
}

#[laravel::test]
async fn ac_aslot_02_a_slot_with_an_unknown_type_resource_or_input_stops_the_boot() {
    let messages = [
        boot_failure::<BrokenWith<SLOT_UNKNOWN_TYPE>>().await,
        boot_failure::<BrokenWith<SLOT_UNKNOWN_RESOURCE>>().await,
        boot_failure::<BrokenWith<SLOT_UNKNOWN_INPUT>>().await,
    ];

    for (message, part) in messages.iter().zip([
        "leaf slot broken.items: unknown content type product",
        "leaf slot broken.items: unknown resource nope",
        "leaf slot broken.items: parent is not an input of broken_item_list",
    ]) {
        assert!(message.contains(part), "{part:?} is not in: {message}");
    }
}
