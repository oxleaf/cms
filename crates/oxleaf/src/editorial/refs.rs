//! What a document's references point at, as validation may know it.

use std::collections::HashMap;

use crate::id::{AssetId, LeafId};
use crate::query::{Load, QuerySpec, ReadScope};
use crate::schema::{AssetFacts, LeafFacts, RefLookup, RefTarget, Reference};
use crate::storage::{StorageError, StorageRead, Variant};

/// The most leaves one lookup statement names.
const IDS_PER_STATEMENT: usize = 1_000;

/// The reference lookup of a document on a site: the content type of each referenced leaf that
/// exists, is not in the trash and belongs to the site's group. Assets are not known here, which
/// validation does not count as a problem.
#[derive(Clone, Debug, Default)]
pub(crate) struct KnownTargets {
    leaves: HashMap<LeafId, String>,
}

impl KnownTargets {
    /// Looks up the leaf targets of `references` in the group of `site`, batched.
    ///
    /// # Errors
    ///
    /// The storage errors of the reads.
    pub(crate) async fn load(
        read: &dyn StorageRead,
        site: &str,
        references: &[Reference],
    ) -> Result<KnownTargets, StorageError> {
        let mut ids: Vec<LeafId> = Vec::new();
        for reference in references {
            if let RefTarget::Leaf(leaf) = reference.target
                && !ids.contains(&leaf)
            {
                ids.push(leaf);
            }
        }
        let mut leaves = HashMap::new();
        for chunk in ids.chunks(IDS_PER_STATEMENT) {
            let found = read.find(&summaries_of(site, chunk.to_vec())).await?;
            for summary in found.summaries {
                leaves.insert(summary.id, summary.content_type);
            }
        }
        Ok(KnownTargets { leaves })
    }
}

impl RefLookup for KnownTargets {
    fn leaf(&self, id: LeafId) -> Option<LeafFacts> {
        self.leaves.get(&id).map(|content_type| LeafFacts {
            content_type: content_type.clone(),
        })
    }

    fn asset(&self, _id: AssetId) -> Option<AssetFacts> {
        None
    }
}

/// The working-draft summaries of the leaves `ids` on `site`, placeholders included.
pub(crate) fn summaries_of(site: &str, ids: Vec<LeafId>) -> QuerySpec {
    QuerySpec {
        site: Some(site.to_owned()),
        variant: Variant::Draft,
        include_absent: true,
        content_types: None,
        ids: Some(ids),
        tree: None,
        scope: ReadScope::all(),
        filters: Vec::new(),
        statuses: None,
        matching: None,
        order: Vec::new(),
        limit: None,
        offset: 0,
        load: Load::Summaries,
        child_count: false,
        values: Vec::new(),
    }
}
