//! What a document's references point at, as validation may know it.

use std::collections::HashMap;

use crate::action::Error;
use crate::id::{AssetId, LeafId};
use crate::query::{Load, QuerySpec, ReadScope};
use crate::schema::{AssetFacts, AssetKind, LeafFacts, RefLookup, RefTarget, Reference};
use crate::storage::{Exec, StorageRead, Variant};

/// The most leaves one lookup statement names.
const IDS_PER_STATEMENT: usize = 1_000;

/// The reference lookup of a document on a site: the content type of each referenced leaf that
/// exists, is not in the trash and belongs to the site's group, and the kind of each referenced
/// asset in the library, as `oxleaf::asset::lookup` reports it. A target that is not known here is
/// not a problem for validation.
#[derive(Clone, Debug, Default)]
pub(crate) struct KnownTargets {
    leaves: HashMap<LeafId, String>,
    assets: HashMap<AssetId, AssetKind>,
}

impl KnownTargets {
    /// Looks up the leaf targets of `references` in the group of `site`, batched. The asset
    /// targets are added by [`with_assets`](Self::with_assets).
    ///
    /// # Errors
    ///
    /// The storage errors of the reads.
    pub(crate) async fn load(
        read: &dyn StorageRead,
        site: &str,
        references: &[Reference],
    ) -> Result<KnownTargets, Error> {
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
        Ok(KnownTargets {
            leaves,
            assets: HashMap::new(),
        })
    }

    /// Adds the kinds of the asset targets of `references` that are in the library, read through
    /// `exec`: a connection of the app, or inside an action's transaction scope its transaction.
    ///
    /// # Errors
    ///
    /// The storage errors of the read.
    pub(crate) async fn with_assets(
        mut self,
        exec: &Exec<'_>,
        references: &[Reference],
    ) -> Result<KnownTargets, Error> {
        let mut ids: Vec<AssetId> = Vec::new();
        for reference in references {
            if let RefTarget::Asset(asset) = reference.target
                && !ids.contains(&asset)
            {
                ids.push(asset);
            }
        }
        self.assets = crate::asset::states_in(exec, &ids)
            .await?
            .into_iter()
            .filter(|(_, state)| !state.in_trash)
            .map(|(id, state)| (id, state.kind))
            .collect();
        Ok(self)
    }
}

impl RefLookup for KnownTargets {
    fn leaf(&self, id: LeafId) -> Option<LeafFacts> {
        self.leaves.get(&id).map(|content_type| LeafFacts {
            content_type: content_type.clone(),
        })
    }

    fn asset(&self, id: AssetId) -> Option<AssetFacts> {
        self.assets.get(&id).map(|kind| AssetFacts { kind: *kind })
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
