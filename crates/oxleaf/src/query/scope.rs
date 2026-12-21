use crate::id::LeafId;
use crate::storage::ParentRef;

/// Which leaves a principal may see, applied inside the statement that filters, orders and cuts a
/// read.
#[derive(Clone, Debug)]
pub struct ReadScope {
    rules: Rules,
}

#[derive(Clone, Debug)]
enum Rules {
    All,
    AnyOf(Vec<ScopeRule>),
}

impl ReadScope {
    /// No restriction.
    #[must_use]
    pub fn all() -> ReadScope {
        ReadScope { rules: Rules::All }
    }

    /// Nothing.
    #[must_use]
    pub fn none() -> ReadScope {
        ReadScope {
            rules: Rules::AnyOf(Vec::new()),
        }
    }

    /// A leaf on site `S` is in scope when at least one rule has `site` `S`, the leaf is in its
    /// `include`, in none of its `exclude`, and of one of its `content_types` when given.
    #[must_use]
    pub fn any_of(rules: Vec<ScopeRule>) -> ReadScope {
        ReadScope {
            rules: Rules::AnyOf(rules),
        }
    }

    /// `None` for no restriction; otherwise the rules, of which none is `ReadScope::none()`.
    pub(crate) fn rules(&self) -> Option<&[ScopeRule]> {
        match &self.rules {
            Rules::All => None,
            Rules::AnyOf(rules) => Some(rules),
        }
    }
}

/// One rule of a read scope.
#[derive(Clone, Debug)]
pub struct ScopeRule {
    /// The handle of the site the rule applies to.
    pub site: String,
    /// The leaves the rule lets through.
    pub include: TreeSet,
    /// The leaves the rule keeps out, even when `include` has them.
    pub exclude: Vec<TreeSet>,
    /// Only leaves of these content types; `None` for every content type.
    pub content_types: Option<Vec<String>>,
}

/// A set of leaves of a tree, evaluated on parent and lineage (so it holds for placeholders
/// too). A tree set that names an unknown leaf or a leaf in the trash selects nothing.
#[derive(Clone, Debug)]
pub enum TreeSet {
    /// Every leaf of both trees.
    All,
    /// The root leaf and everything below it.
    SiteTree,
    /// Everything below `/_data`.
    DataTree,
    /// The leaf itself.
    Leaf(LeafId),
    /// The direct children of a root or of a leaf.
    ChildrenOf(ParentRef),
    /// The direct children of any of the named leaves, at most 1,000 parents.
    ChildrenOfAny(Vec<LeafId>),
    /// Every leaf below the leaf, without the leaf itself.
    DescendantsOf(LeafId),
    /// The leaf and its descendants.
    SubtreeOf(LeafId),
}
