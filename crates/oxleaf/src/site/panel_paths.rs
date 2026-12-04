//! Panel paths over the stored tree (docs/spec/content-model.md 8.5; multisite.md "Provides",
//! `panel_paths`): a panel's paths are paths on the first site of its site group, resolved to the
//! leaves that are not in the trash when the panel is read.
//!
//! `PanelPaths::leaf_at` is synchronous, so [`load`] resolves every path the group's panels name
//! at once, in one statement, from the state its `Exec` sees: a `Tx` sees its own writes, the
//! committed-state reader sees what is committed. Permission evaluation (`oxleaf::auth::Access`)
//! uses it for panel-limited access; the leaf slice can offer it as
//! `oxleaf::site::tree::panel_paths`.

use crate::id::LeafId;
use crate::schema::{PanelKind, PanelPaths};
use crate::storage::{Exec, StorageError};

/// The path of the `/_data` system node: a list panel's `from` that is not a leaf.
const DATA_ROOT: &str = "/_data";

/// The leaves at the paths of one site group's panels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StoredPanelPaths {
    site_group: String,
    /// Path to leaf, for every path that resolved.
    leaves: Vec<(String, LeafId)>,
}

impl PanelPaths for StoredPanelPaths {
    fn leaf_at(&self, site_group: &str, path: &str) -> Option<LeafId> {
        if site_group != self.site_group {
            return None;
        }
        self.leaves
            .iter()
            .find(|(stored, _)| stored == path)
            .map(|(_, leaf)| *leaf)
    }
}

/// Resolves every path of the site group's panels (`from`, `leaf` and the excluded paths) on the
/// first site of the group. A group without panels or sites reads nothing.
pub(crate) async fn load(
    exec: &mut Exec<'_>,
    site_group: &str,
) -> Result<StoredPanelPaths, StorageError> {
    let shared = exec.shared();
    let mut paths: Vec<String> = Vec::new();
    for panel in shared.schema.panels(site_group) {
        let from = match panel.kind {
            PanelKind::List | PanelKind::Tree => panel.from.as_deref(),
            PanelKind::Single => panel.leaf.as_deref(),
        };
        for path in from
            .into_iter()
            .chain(panel.exclude.iter().map(String::as_str))
        {
            if path != DATA_ROOT && !paths.iter().any(|known| known == path) {
                paths.push(path.to_owned());
            }
        }
    }
    let first_site = shared
        .sites
        .group(site_group)
        .and_then(|group| group.sites().first())
        .map(|site| site.handle().to_owned());
    let leaves = match first_site {
        Some(site) => crate::storage::leaves_at(exec, &site, &paths).await?,
        None => Vec::new(),
    };
    Ok(StoredPanelPaths {
        site_group: site_group.to_owned(),
        leaves,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_resolves_only_in_its_own_group() {
        let home = LeafId::new();
        let paths = StoredPanelPaths {
            site_group: "demo".to_owned(),
            leaves: vec![("/".to_owned(), home)],
        };

        assert_eq!(paths.leaf_at("demo", "/"), Some(home));
        assert_eq!(paths.leaf_at("demo", "/news"), None);
        assert_eq!(paths.leaf_at("brand-b", "/"), None);
    }
}
