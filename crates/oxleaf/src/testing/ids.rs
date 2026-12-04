//! The identifiers of seeds (docs/spec/harness.md 7.1 rule 2): every UUID a seed writes is
//! derived from a symbolic name.

use sha1::{Digest, Sha1};
use uuid::Uuid;

/// The namespace of every seed identifier.
const NAMESPACE: Uuid = Uuid::from_u128(0x0a1e_af00_f1c5_4000_8000_0000_0000_0001);

/// The identifier of a symbolic name: `UUID version 5 (namespace
/// 0a1eaf00-f1c5-4000-8000-000000000001, name)`. The name is the one ACs use: `leaf.about`,
/// `asset.heroMountains`, `user.paula`, `uid.aboutHero`.
///
/// ```ignore
/// let about = oxleaf::id::LeafId::from_uuid(oxleaf::testing::fixture_id("leaf.about"))?;
/// ```
#[must_use]
pub fn fixture_id(name: &str) -> Uuid {
    let mut hasher = Sha1::new();
    hasher.update(NAMESPACE.as_bytes());
    hasher.update(name.as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    uuid::Builder::from_sha1_bytes(bytes).into_uuid()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_give_the_uuids_of_rfc_9562_version_5() {
        // The reference values come from Python's `uuid.uuid5` with the same namespace.
        let about = fixture_id("leaf.about");

        assert_eq!(about.to_string(), "350ab8c9-b717-58f4-a47e-aec78bb8e198");
        assert_eq!(about.get_version_num(), 5);
        assert_eq!(about, fixture_id("leaf.about"));
        assert_eq!(
            fixture_id("leaf.team").to_string(),
            "b93fd67a-fb76-5e9a-bc82-9cd58754513f"
        );
        assert_eq!(
            fixture_id("lab.a").to_string(),
            "724905c4-6232-53f9-bc58-f6f9f52c28d4"
        );
    }
}
