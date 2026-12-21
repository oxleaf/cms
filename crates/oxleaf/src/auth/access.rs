//! Permission evaluation: [`Access`], the one place where a permission rule is implemented. The
//! dispatcher and every read ask it; nothing else checks a permission.
//!
//! `Access` reads the principal's user and role assignments at every call and caches nothing, so a
//! role change, a deactivation or a new assignment applies to the next call. It reads through
//! `storage::Reader` on the app's default connection, as any framework query does: committed state,
//! or the state of the framework transaction its task runs in, the scope of the action's `Tx`
//! included; only [`read_scope`](Access::read_scope) reads through the `Tx` it is given.
//!
//! Panel-limited access needs the panels that include a leaf: the panel paths of the leaf's group
//! are resolved on the group's first site, and the leaf's place comes from its stored lineage, so a
//! leaf in the trash is evaluated at its kept parent and position.
//!
//! An agent token holds the intersection of its scopes and what its owner holds at the moment of
//! the call: per site of its scopes, the owner's assignments that cover the site, each cut down to
//! the leaf actions the scopes list there (never `translate` or `move`) and to the scoped
//! capabilities the scopes justify; and the install-wide asset capabilities a token may hold. A
//! token whose row is gone or expired, or whose owner is not active, holds nothing. The token's row
//! is read at most once per dispatch: the dispatcher loads it when it authenticates the principal
//! and runs the dispatch with it ([`with_loaded_token`]).

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::future::Future;

use serde::Serialize;

use super::token::{SCOPE_ACTIONS, TokenRecord, TokenScopes};
use super::{AssignmentInput, Capability, LeafAction, PanelLimit, Roles, Scope, UserStatus, store};
use crate::action::{Actor, Error, ErrorData, ErrorKind, Principal, Source};
use crate::id::{LeafId, TokenId, UserId};
use crate::query::{ReadScope, ScopeRule, TreeSet};
use crate::schema::{LeafPlace, PanelKind, PanelRoot};
use crate::site::SiteRegistry;
use crate::site::panel_paths::{self, StoredPanelPaths};
use crate::storage::{Exec, ParentRef, Reader, Shared, StoredPlace, Tx};

/// Permission evaluation: a singleton of the app's container (`app.resolve::<Access>()`),
/// registered by `OxleafServiceProvider`.
///
/// Every method that returns a `Result` fails with `PermissionDenied`, whose payload names the
/// permission (a leaf action or capability in its wire form) and the site where one applies;
/// `Internal` or `Unavailable` only when the database fails. The `system` actor and a principal
/// with the source `scheduler` pass every check, except that `trash.empty` is for a user actor
/// only. An agent token holds what its scopes and its owner both hold.
pub struct Access {
    reader: Reader,
}

impl fmt::Debug for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Access").finish_non_exhaustive()
    }
}

/// What a principal sees: the sites it may access and the install-wide capabilities it holds.
/// `session_get` returns it as `access`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct AccessSummary {
    /// The sites the principal may access, in group order, then site order.
    pub sites: Vec<SiteAccess>,
    /// The install-wide capabilities held: the core ones in declaration order, then the extension
    /// ones in registration order.
    pub capabilities: Vec<Capability>,
}

/// What a principal may do on one site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct SiteAccess {
    /// The site's handle.
    pub site: String,
    /// The handle of the site group the site belongs to.
    pub site_group: String,
    /// The union over the assignments that cover the site, `view` included, in declaration order.
    pub leaf_actions: Vec<LeafAction>,
    /// The scoped capabilities held on the site: the core ones, then the extension ones.
    pub capabilities: Vec<Capability>,
    /// The panels the principal may view on the site, in declared order.
    pub panels: Vec<PanelAccess>,
}

/// One panel a principal may view on a site, with the leaf actions the assignments that reach it
/// allow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct PanelAccess {
    /// The panel's handle.
    pub panel: String,
    /// The union of the leaf actions the reaching assignments allow, in declaration order; never
    /// empty.
    pub leaf_actions: Vec<LeafAction>,
}

/// Where in a site group a principal may perform a leaf action ([`Access::group_reach`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// On every leaf, on every site of the group.
    All,
    /// On no leaf (also for a group without sites).
    Nothing,
    /// On the leaves a panel limit includes, or on some sites only: decided per leaf.
    Some,
}

/// Which leaves of a site list reads return for a principal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewFilter {
    /// No assignment covers the site.
    Nothing,
    /// An assignment that covers the site has no panel limit.
    All,
    /// The union of the panels the assignments that cover the site name, in declared order.
    Panels(Vec<String>),
}

/// The app's one `Access`, which reads on the default connection.
#[laravel::container::singleton]
async fn access(container: laravel::container::Container) -> laravel::Result<Access> {
    Ok(Access::new(
        crate::install::storage_reader(&container).await?,
    ))
}

impl Access {
    /// Permission evaluation that reads an app's database through `reader`.
    pub(crate) fn new(reader: Reader) -> Access {
        Access { reader }
    }

    /// The schema description, the sites and the roles of the app.
    fn shared(&self) -> &Shared {
        self.reader.shared()
    }

    /// What the principal holds now, as the reader sees it.
    async fn holder(&self, principal: &Principal) -> Result<Holder, Error> {
        holder(&mut self.reader.exec(), self.shared(), principal).await
    }

    /// Whether the principal may perform a leaf action on a leaf on a site: the site belongs to the
    /// leaf's group, and an assignment of the active user whose scope covers the site allows the
    /// action, with no panel limit or naming a panel that includes the leaf. A leaf in the trash is
    /// evaluated at its kept parent and position.
    ///
    /// # Errors
    ///
    /// `PermissionDenied` with the action and the site, also for an unknown leaf or site.
    pub async fn leaf(
        &self,
        p: &Principal,
        action: LeafAction,
        leaf: LeafId,
        site: &str,
    ) -> Result<(), Error> {
        if self.leaf_allows(p, leaf, site, &[action]).await? {
            Ok(())
        } else {
            Err(denied_leaf(action, site))
        }
    }

    /// Whether the principal may perform a leaf action on a leaf that does not exist yet: a leaf of
    /// `content_type` under `parent` on `site`. `parent` `None` is the root that fits the content
    /// type (the root leaf's place, or directly under `/_data`): a root is included by no panel, so
    /// only an assignment without a panel limit allows it.
    ///
    /// # Errors
    ///
    /// `PermissionDenied` with the action and the site, also for an unknown site, an unknown
    /// parent and a parent of another site group.
    pub async fn leaf_at(
        &self,
        p: &Principal,
        action: LeafAction,
        parent: Option<LeafId>,
        content_type: &str,
        site: &str,
    ) -> Result<(), Error> {
        let denied = || denied_leaf(action, site);
        let shared = self.shared();
        let Some(group) = shared.sites.group_of(site) else {
            return Err(denied());
        };
        let holder = self.holder(p).await?;
        let grants = match &holder {
            Holder::Nothing => return Err(denied()),
            Holder::Everything => None,
            Holder::Grants(grants) => {
                if matches!(need(grants, action, site, &shared.sites), Need::No) {
                    return Err(denied());
                }
                Some(grants.as_slice())
            }
        };
        let parent = match parent {
            Some(parent) => match crate::storage::place(&mut self.reader.exec(), parent).await? {
                Some(place) if place.site_group == group.handle() => Some(place),
                _ => return Err(denied()),
            },
            None => None,
        };
        let Some(grants) = grants else {
            return Ok(());
        };
        let ancestors: Vec<LeafId> = parent
            .iter()
            .flat_map(|parent| std::iter::once(parent.id).chain(parent.ancestors.iter().copied()))
            .collect();
        let prospective = parent.as_ref().map(|parent| LeafPlace {
            id: LeafId::new(),
            content_type,
            ancestors: &ancestors,
            under_data: parent.under_data,
        });
        let mut panels = Panels::new(shared, group.handle());
        if panels
            .allows(
                &mut self.reader.exec(),
                grants,
                action,
                site,
                prospective.as_ref(),
            )
            .await?
        {
            Ok(())
        } else {
            Err(denied())
        }
    }

    /// Whether the principal may write a leaf's document on a site with `UpdateLeaf`: `edit` allows
    /// every change; `translate` allows a change that leaves every shared field as stored
    /// (`changes_shared` false).
    ///
    /// # Errors
    ///
    /// `PermissionDenied` with the permission `edit` and the site.
    pub async fn update(
        &self,
        p: &Principal,
        leaf: LeafId,
        site: &str,
        changes_shared: bool,
    ) -> Result<(), Error> {
        let wanted: &[LeafAction] = if changes_shared {
            &[LeafAction::Edit]
        } else {
            &[LeafAction::Edit, LeafAction::Translate]
        };
        if self.leaf_allows(p, leaf, site, wanted).await? {
            Ok(())
        } else {
            Err(denied_leaf(LeafAction::Edit, site))
        }
    }

    /// The subtree rule of move and reorder: `move` on every leaf of the subtree on every site
    /// where that leaf is enabled; for a move (`new_parent` `Some`) also `move` on the new parent
    /// on every site where the leaf or a descendant is enabled. `None` is a reorder, `Some(None)` a
    /// move to the root, which no panel includes. Leaves in the trash under another item are
    /// skipped. A subtree enabled on no site is evaluated on the sites where its leaf has a
    /// document.
    ///
    /// # Errors
    ///
    /// `PermissionDenied` with the permission `move` and the first site where it is missing.
    pub async fn subtree_move(
        &self,
        p: &Principal,
        leaf: LeafId,
        new_parent: Option<Option<LeafId>>,
    ) -> Result<(), Error> {
        let action = LeafAction::Move;
        let holder = self.holder(p).await?;
        if matches!(holder, Holder::Nothing) {
            return Err(denied_subtree(action, None));
        }
        let members = crate::storage::subtree(&mut self.reader.exec(), leaf).await?;
        let Some(root) = members.first() else {
            return Err(denied_subtree(action, None));
        };
        let mut panels = Panels::new(self.shared(), &root.site_group);
        self.check_move(&holder, root, &members, new_parent, &mut panels)
            .await
    }

    /// The subset of these siblings the principal may reorder. Resolve the assignments,
    /// subtrees and panel paths together when the rights differ by site or panel.
    pub(crate) async fn reorderable_siblings(
        &self,
        principal: &Principal,
        group: &str,
        siblings: &[LeafId],
    ) -> Result<HashSet<LeafId>, Error> {
        let roots: HashSet<_> = siblings.iter().copied().collect();
        let holder = self.holder(principal).await?;
        match holder.group_reach(LeafAction::Move, group, &self.shared().sites) {
            Reach::All => return Ok(roots),
            Reach::Nothing => return Ok(HashSet::new()),
            Reach::Some => {}
        }
        let mut panels = Panels::new(self.shared(), group);
        let places = crate::storage::sibling_subtrees(&mut self.reader.exec(), siblings).await?;
        let mut allowed = HashSet::new();
        for members in places.chunk_by(|_, next| !roots.contains(&next.id)) {
            let root = &members[0];
            match self
                .check_move(&holder, root, members, None, &mut panels)
                .await
            {
                Ok(()) => {
                    allowed.insert(root.id);
                }
                Err(error) if error.kind == ErrorKind::PermissionDenied => {}
                Err(error) => return Err(error),
            }
        }
        Ok(allowed)
    }

    async fn check_move(
        &self,
        holder: &Holder,
        root: &StoredPlace,
        members: &[StoredPlace],
        new_parent: Option<Option<LeafId>>,
        panels: &mut Panels<'_>,
    ) -> Result<(), Error> {
        let action = LeafAction::Move;
        let shared = self.shared();
        let group = root.site_group.clone();
        // The sites of the group on which the leaf or one of its descendants is enabled.
        let mut pairs: Vec<(&StoredPlace, String)> = members
            .iter()
            .flat_map(|member| {
                member
                    .enabled_sites()
                    .map(move |site| (member, site.to_owned()))
            })
            .collect();
        let mut sites: Vec<String> = group_sites(&shared.sites, &group)
            .into_iter()
            .filter(|site| pairs.iter().any(|(_, enabled)| enabled == site))
            .collect();
        if sites.is_empty() {
            sites = root.document_sites().map(str::to_owned).collect();
            pairs = sites.iter().map(|site| (root, site.clone())).collect();
        }
        let parent = match new_parent {
            Some(Some(parent)) => {
                match crate::storage::place(&mut self.reader.exec(), parent).await? {
                    Some(place) if place.site_group == group => Some(Some(place)),
                    _ => return Err(denied_subtree(action, None)),
                }
            }
            Some(None) => Some(None),
            None => None,
        };
        let grants = match holder {
            Holder::Everything => return Ok(()),
            Holder::Nothing => return Err(denied_subtree(action, None)),
            Holder::Grants(grants) => grants,
        };
        if pairs.is_empty() {
            return Err(denied_subtree(action, None));
        }
        for (member, site) in &pairs {
            let place = member.place();
            if !panels
                .allows(&mut self.reader.exec(), grants, action, site, Some(&place))
                .await?
            {
                return Err(denied_subtree(action, Some(site)));
            }
        }
        if let Some(parent) = &parent {
            let place = parent.as_ref().map(StoredPlace::place);
            for site in &sites {
                if !panels
                    .allows(
                        &mut self.reader.exec(),
                        grants,
                        action,
                        site,
                        place.as_ref(),
                    )
                    .await?
                {
                    return Err(denied_subtree(action, Some(site)));
                }
            }
        }
        Ok(())
    }

    /// The subtree rule of delete and restore: `delete` on every leaf of the subtree on every site
    /// where that leaf has a document. For a leaf in the trash (a restore) the subtree is the
    /// leaves that carry its trash mark; otherwise leaves in the trash under another item are
    /// skipped.
    ///
    /// # Errors
    ///
    /// `PermissionDenied` with the permission `delete` and the first site where it is missing.
    pub async fn subtree_delete(&self, p: &Principal, leaf: LeafId) -> Result<(), Error> {
        let action = LeafAction::Delete;
        let holder = self.holder(p).await?;
        let grants = match &holder {
            Holder::Nothing => return Err(denied_subtree(action, None)),
            Holder::Everything => None,
            Holder::Grants(grants) => Some(grants),
        };
        let members = crate::storage::subtree(&mut self.reader.exec(), leaf).await?;
        let Some(root) = members.first() else {
            return Err(denied_subtree(action, None));
        };
        let Some(grants) = grants else {
            return Ok(());
        };
        let pairs: Vec<(&StoredPlace, &str)> = members
            .iter()
            .flat_map(|member| member.document_sites().map(move |site| (member, site)))
            .collect();
        if pairs.is_empty() {
            return Err(denied_subtree(action, None));
        }
        let mut panels = Panels::new(self.shared(), &root.site_group);
        for (member, site) in pairs {
            let place = member.place();
            if !panels
                .allows(&mut self.reader.exec(), grants, action, site, Some(&place))
                .await?
            {
                return Err(denied_subtree(action, Some(site)));
            }
        }
        Ok(())
    }

    /// Whether the principal holds a capability: a scoped one (`redirects.*`) on `site`, through an
    /// assignment whose role has it and whose scope covers the site, whatever its panel limit; an
    /// install-wide one through any assignment, whatever its scope. A scoped capability asked
    /// without a site is not held. `trash.empty` is for a user actor only.
    ///
    /// # Errors
    ///
    /// `PermissionDenied` with the capability and the site, when one was given.
    pub async fn capability(
        &self,
        p: &Principal,
        capability: Capability,
        site: Option<&str>,
    ) -> Result<(), Error> {
        let denied = || denied_capability(capability, site);
        if capability == Capability::TrashEmpty && !matches!(p.actor(), Actor::User { .. }) {
            return Err(denied());
        }
        let held = match self.holder(p).await? {
            Holder::Everything => true,
            Holder::Nothing => false,
            Holder::Grants(grants) => holds(&grants, capability, site, &self.shared().sites),
        };
        if held { Ok(()) } else { Err(denied()) }
    }

    /// Whether the principal may edit the alt text of assets for a site: it holds `assets.edit`,
    /// and an assignment whose scope covers the site allows `edit` or `translate`. An agent token
    /// also needs `edit` on the site in its scopes.
    ///
    /// # Errors
    ///
    /// `PermissionDenied` with the site and the permission `assets.edit`, or, when only the leaf
    /// action on the site is missing, `translate` (`edit` for an agent token, which never holds
    /// `translate`).
    pub async fn alt_text(&self, p: &Principal, site: &str) -> Result<(), Error> {
        let grants = match self.holder(p).await? {
            Holder::Everything => return Ok(()),
            Holder::Nothing => return Err(denied_capability(Capability::AssetsEdit, Some(site))),
            Holder::Grants(grants) => grants,
        };
        let sites = &self.shared().sites;
        if !holds(&grants, Capability::AssetsEdit, None, sites) {
            return Err(denied_capability(Capability::AssetsEdit, Some(site)));
        }
        let on_site = grants
            .iter()
            .any(|grant| grant.covers(site, sites) && grant.alt_text);
        if on_site {
            Ok(())
        } else if matches!(p.actor(), Actor::Token { .. }) {
            Err(denied_leaf(LeafAction::Edit, site))
        } else {
            Err(denied_leaf(LeafAction::Translate, site))
        }
    }

    /// Whether the principal may give or take away an assignment without escalation: for every site
    /// the scope covers, every leaf action of the role held there through an assignment without a
    /// panel limit (or, for a panel limit, per panel through an assignment that is unrestricted or
    /// names it), `edit` counting as `translate`; every scoped capability of the role held on those
    /// sites; every install-wide capability of the role held. The `system` actor is not bound by
    /// the rule. A role, site group or site that is not registered gives nothing, so it is not
    /// refused here: the action reports it as `InvalidInput`.
    ///
    /// # Errors
    ///
    /// `PermissionDenied` with the reason `escalation`, the first permission the principal does not
    /// hold and its site; for an agent token (which never holds `users.manage`) or a user who is
    /// not active, with the permission `users.manage`.
    pub async fn assignable(
        &self,
        p: &Principal,
        assignment: &AssignmentInput,
    ) -> Result<(), Error> {
        if matches!(p.actor(), Actor::Token { .. } | Actor::Extension { .. })
            && p.source() != Source::Scheduler
        {
            return Err(denied_capability(Capability::UsersManage, None));
        }
        let grants = match self.holder(p).await? {
            Holder::Everything => return Ok(()),
            Holder::Nothing => return Err(denied_capability(Capability::UsersManage, None)),
            Holder::Grants(grants) => grants,
        };
        let shared = self.shared();
        let Some(role) = shared.roles.get(&assignment.role) else {
            return Ok(());
        };
        let covered = scope_sites(&assignment.scope, &shared.sites);
        for site in &covered {
            for &action in role.leaf_actions() {
                // `edit` allows everything `translate` does, so whoever holds `edit` gives
                // `translate` without escalating: the fixture's Administrator, whose role has no
                // `translate`, "can assign everything".
                let held = |grant: &&Grant| {
                    grant.covers(site, &shared.sites)
                        && (grant.allows(action)
                            || (action == LeafAction::Translate && grant.allows(LeafAction::Edit)))
                };
                let ok = match &assignment.panels {
                    PanelLimit::All => grants.iter().filter(held).any(Grant::unrestricted),
                    PanelLimit::Only(panels) => panels
                        .iter()
                        .all(|panel| grants.iter().filter(held).any(|grant| grant.names(panel))),
                };
                if !ok {
                    return Err(escalation(action.as_str(), Some(site)));
                }
            }
        }
        for &capability in role.capabilities() {
            if capability.is_scoped() {
                for site in &covered {
                    if !holds(&grants, capability, Some(site), &shared.sites) {
                        return Err(escalation(capability.as_str(), Some(site)));
                    }
                }
            } else if !holds(&grants, capability, None, &shared.sites) {
                return Err(escalation(capability.as_str(), None));
            }
        }
        Ok(())
    }

    /// Whether the principal may list the leaves of a site group through the picker reads: it may
    /// access at least one site of the group. An agent token needs `view` on a site of the group,
    /// whose owner may then access the group; an extension's own actor, which holds no leaf action,
    /// never may.
    pub async fn can_reference(&self, p: &Principal, site_group: &str) -> bool {
        let shared = self.shared();
        let Some(group) = shared.sites.group(site_group) else {
            return false;
        };
        let token = !matches!(p.actor(), Actor::User { .. });
        match self.holder(p).await {
            Ok(Holder::Everything) => true,
            Ok(Holder::Grants(grants)) => group.sites().iter().any(|site| {
                grants.iter().any(|grant| {
                    grant.covers(site.handle(), &shared.sites)
                        && (!token || grant.allows(LeafAction::View))
                })
            }),
            Ok(Holder::Nothing) | Err(_) => false,
        }
    }

    /// Which leaves of a site list reads return for the principal: `All` when an assignment that
    /// covers the site and allows `view` has no panel limit; else `Panels` with the union of the
    /// panels such assignments name; `Nothing` when none covers the site.
    pub async fn view_filter(&self, p: &Principal, site: &str) -> ViewFilter {
        match self.holder(p).await {
            Ok(holder) => view_filter(&holder, site, self.shared()),
            Err(_) => ViewFilter::Nothing,
        }
    }

    /// The view filter of a site as the read scope that storage evaluates inside its read
    /// statements, read through `tx`: `Nothing` is `ReadScope::none()`, `All` one rule over the
    /// whole site, `Panels` one rule per panel whose root resolves.
    ///
    /// # Errors
    ///
    /// `Internal` when the database fails.
    pub async fn read_scope(
        &self,
        p: &Principal,
        site: &str,
        tx: &mut Tx,
    ) -> Result<ReadScope, Error> {
        let shared = self.shared();
        let holder = tx
            .scope(async |tx| holder(&mut tx.framework(), shared, p).await)
            .await?;
        let panels = match view_filter(&holder, site, shared) {
            ViewFilter::Panels(panels) => panels,
            filter => return Ok(scope_of(&filter, site, shared, None)),
        };
        let Some(group) = shared.sites.group_of(site).map(|group| group.handle()) else {
            return Ok(ReadScope::none());
        };
        let paths = tx
            .scope(async |tx| panel_paths::load(&mut tx.framework(), group).await)
            .await?;
        Ok(scope_of(
            &ViewFilter::Panels(panels),
            site,
            shared,
            Some(&paths),
        ))
    }

    /// [`read_scope`](Self::read_scope) on committed state, read through the app's default
    /// connection like the other checks: for the reads, which run without a transaction.
    pub(crate) async fn committed_read_scope(
        &self,
        p: &Principal,
        site: &str,
    ) -> Result<ReadScope, Error> {
        let shared = self.shared();
        let holder = self.holder(p).await?;
        let panels = match view_filter(&holder, site, shared) {
            ViewFilter::Panels(panels) => panels,
            filter => return Ok(scope_of(&filter, site, shared, None)),
        };
        let Some(group) = shared.sites.group_of(site).map(|group| group.handle()) else {
            return Ok(ReadScope::none());
        };
        let paths = panel_paths::load(&mut self.reader.exec(), group).await?;
        Ok(scope_of(
            &ViewFilter::Panels(panels),
            site,
            shared,
            Some(&paths),
        ))
    }

    /// The leaf actions the principal holds on a stored leaf on a site, in declaration order: an
    /// action is held when [`leaf`](Self::leaf) would allow it. Empty for an unknown leaf or site
    /// and for a site of another group.
    ///
    /// # Errors
    ///
    /// `Internal` or `Unavailable` when the database fails.
    pub(crate) async fn leaf_actions(
        &self,
        p: &Principal,
        leaf: LeafId,
        site: &str,
    ) -> Result<Vec<LeafAction>, Error> {
        Ok(self
            .leaf_actions_on(p, leaf, &[site])
            .await?
            .pop()
            .unwrap_or_default())
    }

    /// [`leaf_actions`](Self::leaf_actions) on each of `sites`, in their order: the principal's
    /// assignments, the leaf's place and the panels that include it are read once for all of them.
    ///
    /// # Errors
    ///
    /// `Internal` or `Unavailable` when the database fails.
    pub(crate) async fn leaf_actions_on(
        &self,
        p: &Principal,
        leaf: LeafId,
        sites: &[&str],
    ) -> Result<Vec<Vec<LeafAction>>, Error> {
        let none = || vec![Vec::new(); sites.len()];
        let shared = self.shared();
        if sites
            .iter()
            .all(|site| shared.sites.group_of(site).is_none())
        {
            return Ok(none());
        }
        let holder = self.holder(p).await?;
        let grants = match &holder {
            Holder::Nothing => return Ok(none()),
            Holder::Everything => None,
            Holder::Grants(grants) => Some(grants.as_slice()),
        };
        let Some(place) = crate::storage::place(&mut self.reader.exec(), leaf).await? else {
            return Ok(none());
        };
        let Some(group) = shared.sites.group(&place.site_group) else {
            return Ok(none());
        };
        let mut panels = Panels::new(shared, group.handle());
        let leaf_place = place.place();
        let mut held_on = Vec::with_capacity(sites.len());
        for &site in sites {
            let in_group = shared
                .sites
                .group_of(site)
                .is_some_and(|of| of.handle() == group.handle());
            if !in_group {
                held_on.push(Vec::new());
                continue;
            }
            let Some(grants) = grants else {
                held_on.push(LeafAction::ALL.to_vec());
                continue;
            };
            let mut held = Vec::new();
            for action in LeafAction::ALL {
                if panels
                    .allows(
                        &mut self.reader.exec(),
                        grants,
                        action,
                        site,
                        Some(&leaf_place),
                    )
                    .await?
                {
                    held.push(action);
                }
            }
            held_on.push(held);
        }
        Ok(held_on)
    }

    /// For each pair of a stored leaf and a site, whether [`leaf`](Self::leaf) would allow the
    /// action there; the principal's assignments are read once.
    ///
    /// # Errors
    ///
    /// `Internal` or `Unavailable` when the database fails.
    pub(crate) async fn allowed_each(
        &self,
        p: &Principal,
        action: LeafAction,
        pairs: &[(LeafId, &str)],
    ) -> Result<Vec<bool>, Error> {
        let shared = self.shared();
        let holder = self.holder(p).await?;
        let grants = match &holder {
            Holder::Nothing => return Ok(vec![false; pairs.len()]),
            Holder::Everything => None,
            Holder::Grants(grants) => Some(grants.as_slice()),
        };
        let mut places: HashMap<LeafId, Option<StoredPlace>> = HashMap::new();
        let mut panels: HashMap<String, Panels<'_>> = HashMap::new();
        let mut allowed = Vec::with_capacity(pairs.len());
        for &(leaf, site) in pairs {
            let Some(group) = shared.sites.group_of(site) else {
                allowed.push(false);
                continue;
            };
            let place = match places.entry(leaf) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(unknown) => {
                    unknown.insert(crate::storage::place(&mut self.reader.exec(), leaf).await?)
                }
            };
            let Some(place) = place else {
                allowed.push(false);
                continue;
            };
            if place.site_group != group.handle() {
                allowed.push(false);
                continue;
            }
            let Some(grants) = grants else {
                allowed.push(true);
                continue;
            };
            let panels = panels
                .entry(group.handle().to_owned())
                .or_insert_with(|| Panels::new(shared, group.handle()));
            allowed.push(
                panels
                    .allows(
                        &mut self.reader.exec(),
                        grants,
                        action,
                        site,
                        Some(&place.place()),
                    )
                    .await?,
            );
        }
        Ok(allowed)
    }

    /// Where in a site group the principal may perform a leaf action, read from its assignments
    /// alone: on every leaf on every site of the group ([`Reach::All`]: an assignment without a
    /// panel limit allows it on each site), on no leaf ([`Reach::Nothing`]), or only where a
    /// panel limit or a site decides, which takes [`leaf`](Self::leaf) per leaf
    /// ([`Reach::Some`]).
    ///
    /// # Errors
    ///
    /// `Internal` or `Unavailable` when the database fails.
    pub(crate) async fn group_reach(
        &self,
        p: &Principal,
        action: LeafAction,
        group: &str,
    ) -> Result<Reach, Error> {
        Ok(self
            .holder(p)
            .await?
            .group_reach(action, group, &self.shared().sites))
    }

    /// Whether the principal may perform a leaf action on a stored leaf on at least one site of
    /// its group.
    ///
    /// # Errors
    ///
    /// `PermissionDenied` with the action and no site, also for an unknown leaf.
    pub(crate) async fn leaf_anywhere(
        &self,
        p: &Principal,
        action: LeafAction,
        leaf: LeafId,
    ) -> Result<(), Error> {
        let shared = self.shared();
        let sites = match crate::storage::place(&mut self.reader.exec(), leaf).await? {
            Some(place) => group_sites(&shared.sites, &place.site_group),
            None => Vec::new(),
        };
        let pairs: Vec<(LeafId, &str)> = sites.iter().map(|site| (leaf, site.as_str())).collect();
        if self
            .allowed_each(p, action, &pairs)
            .await?
            .into_iter()
            .any(|allowed| allowed)
        {
            Ok(())
        } else {
            Err(permission_denied(
                format!("The principal may not {action} the leaf on any site."),
                action.as_str(),
                None,
                None,
            ))
        }
    }

    /// What the principal sees: the sites it may access, in group order and then site order, each
    /// with its leaf actions, its scoped capabilities and the panels it may view; and the
    /// install-wide capabilities it holds. For an agent token: the sites of its scopes that its
    /// owner may access, with the intersected leaf actions and the capabilities a token may hold.
    /// Empty for a user who is not active, for a token that is gone or expired, and when the
    /// database fails.
    pub async fn summary(&self, p: &Principal) -> AccessSummary {
        let holder = self.holder(p).await.unwrap_or(Holder::Nothing);
        let shared = self.shared();
        let user_actor = matches!(p.actor(), Actor::User { .. });
        let grants = match &holder {
            Holder::Nothing => {
                return AccessSummary {
                    sites: Vec::new(),
                    capabilities: Vec::new(),
                };
            }
            Holder::Everything => None,
            Holder::Grants(grants) => Some(grants.as_slice()),
        };
        let mut sites = Vec::new();
        for group in shared.sites.groups() {
            for site in group.sites() {
                let handle = site.handle();
                let covering: Vec<&Grant> = grants.map_or_else(Vec::new, |grants| {
                    grants
                        .iter()
                        .filter(|grant| grant.covers(handle, &shared.sites))
                        .collect()
                });
                if grants.is_some() && covering.is_empty() {
                    continue;
                }
                let actions_of = |reaching: &[&Grant]| -> Vec<LeafAction> {
                    if grants.is_none() {
                        return LeafAction::ALL.to_vec();
                    }
                    LeafAction::ALL
                        .into_iter()
                        .filter(|action| reaching.iter().any(|grant| grant.allows(*action)))
                        .collect()
                };
                let panels = shared
                    .schema
                    .panels(group.handle())
                    .iter()
                    .filter_map(|def| {
                        let reaching: Vec<&Grant> = covering
                            .iter()
                            .copied()
                            .filter(|grant| grant.names(&def.handle))
                            .collect();
                        let leaf_actions = actions_of(&reaching);
                        (!leaf_actions.is_empty()).then(|| PanelAccess {
                            panel: def.handle.clone(),
                            leaf_actions,
                        })
                    })
                    .collect();
                sites.push(SiteAccess {
                    site: handle.to_owned(),
                    site_group: group.handle().to_owned(),
                    leaf_actions: actions_of(&covering),
                    capabilities: shared
                        .roles
                        .capabilities()
                        .iter()
                        .copied()
                        .filter(|capability| capability.is_scoped())
                        .filter(|capability| {
                            grants.is_none()
                                || covering.iter().any(|grant| grant.holds(*capability))
                        })
                        .collect(),
                    panels,
                });
            }
        }
        let capabilities = shared
            .roles
            .capabilities()
            .iter()
            .copied()
            .filter(|capability| !capability.is_scoped())
            .filter(|capability| *capability != Capability::TrashEmpty || user_actor)
            .filter(|capability| {
                grants.is_none_or(|grants| grants.iter().any(|grant| grant.holds(*capability)))
            })
            .collect();
        AccessSummary {
            sites,
            capabilities,
        }
    }

    /// Whether one of the wanted leaf actions is allowed on a stored leaf on a site.
    async fn leaf_allows(
        &self,
        p: &Principal,
        leaf: LeafId,
        site: &str,
        wanted: &[LeafAction],
    ) -> Result<bool, Error> {
        let shared = self.shared();
        let Some(group) = shared.sites.group_of(site) else {
            return Ok(false);
        };
        let holder = self.holder(p).await?;
        let grants = match &holder {
            Holder::Nothing => return Ok(false),
            Holder::Everything => None,
            Holder::Grants(grants) => {
                if wanted
                    .iter()
                    .all(|action| matches!(need(grants, *action, site, &shared.sites), Need::No))
                {
                    return Ok(false);
                }
                Some(grants.as_slice())
            }
        };
        let Some(place) = crate::storage::place(&mut self.reader.exec(), leaf).await? else {
            return Ok(false);
        };
        if place.site_group != group.handle() {
            return Ok(false);
        }
        let Some(grants) = grants else {
            return Ok(true);
        };
        let mut panels = Panels::new(shared, group.handle());
        let leaf_place = place.place();
        for &action in wanted {
            if panels
                .allows(
                    &mut self.reader.exec(),
                    grants,
                    action,
                    site,
                    Some(&leaf_place),
                )
                .await?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// What a principal holds at the moment of one call: read afresh at every call, never cached.
pub(super) enum Holder {
    /// The `system` actor, and a principal with the source `scheduler`.
    Everything,
    /// A user who is not `active`, an unknown user; an agent token that is gone or expired, or
    /// whose owner is not `active`.
    Nothing,
    /// The assignments of an active user whose roles are registered; an assignment whose role is no
    /// longer registered grants nothing. For an agent token, the owner's assignments cut down to
    /// the token's scopes (see [`token_grants`]).
    Grants(Vec<Grant>),
}

impl Holder {
    /// Resolve group-wide grants once when checking a set of siblings.
    fn group_reach(&self, action: LeafAction, group: &str, sites: &SiteRegistry) -> Reach {
        let grants = match self {
            Holder::Everything => return Reach::All,
            Holder::Nothing => return Reach::Nothing,
            Holder::Grants(grants) => grants,
        };
        let needs: Vec<Need<'_>> = group_sites(sites, group)
            .iter()
            .map(|site| need(grants, action, site, sites))
            .collect();
        if needs.iter().all(|need| matches!(need, Need::No)) {
            Reach::Nothing
        } else if needs.iter().all(|need| matches!(need, Need::Yes)) {
            Reach::All
        } else {
            Reach::Some
        }
    }

    /// Whether the principal may access the site: an assignment covers it.
    pub(super) fn may_access(&self, site: &str, sites: &SiteRegistry) -> bool {
        match self {
            Holder::Everything => sites.site(site).is_some(),
            Holder::Nothing => false,
            Holder::Grants(grants) => grants.iter().any(|grant| grant.covers(site, sites)),
        }
    }
}

/// One assignment as it applies: its scope, its panel limit, and the leaf actions (`view`
/// implied) and capabilities of its registered role.
pub(super) struct Grant {
    /// `None` covers no site: the grant that carries an agent token's install-wide capabilities.
    scope: Option<Scope>,
    panels: PanelLimit,
    leaf_actions: Vec<LeafAction>,
    capabilities: Vec<Capability>,
    /// The grant allows the alt text of assets on the sites it covers, with `assets.edit` held
    /// besides: a user's when its role allows `edit` or `translate`; an agent token's when also the
    /// token's scopes have `edit` on the site.
    alt_text: bool,
}

impl Grant {
    /// The grant of a user's assignment whose role is registered.
    fn of_role(scope: Scope, panels: PanelLimit, role: &super::RegisteredRole) -> Grant {
        let leaf_actions = role.leaf_actions().to_vec();
        Grant {
            scope: Some(scope),
            panels,
            alt_text: leaf_actions.contains(&LeafAction::Edit)
                || leaf_actions.contains(&LeafAction::Translate),
            leaf_actions,
            capabilities: role.capabilities().to_vec(),
        }
    }

    /// The scope covers the site: it is that site, or the site group the site belongs to.
    fn covers(&self, site: &str, sites: &SiteRegistry) -> bool {
        match &self.scope {
            None => false,
            Some(Scope::Site(scoped)) => scoped == site,
            Some(Scope::SiteGroup(group)) => {
                sites.group_of(site).is_some_and(|of| of.handle() == group)
            }
        }
    }

    fn allows(&self, action: LeafAction) -> bool {
        self.leaf_actions.contains(&action)
    }

    fn holds(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    /// The assignment has no panel limit.
    fn unrestricted(&self) -> bool {
        self.panels == PanelLimit::All
    }

    /// The assignment reaches the panel: it has no panel limit or names the panel.
    fn names(&self, panel: &str) -> bool {
        match &self.panels {
            PanelLimit::All => true,
            PanelLimit::Only(panels) => panels.iter().any(|named| named == panel),
        }
    }
}

/// What a principal holds, read through `exec`.
async fn holder(
    exec: &mut Exec<'_>,
    shared: &Shared,
    principal: &Principal,
) -> Result<Holder, Error> {
    match (*principal.actor(), principal.source()) {
        (Actor::Extension { namespace }, _) => Ok(extension_holder(shared, namespace)),
        (Actor::System, _) | (_, Source::Scheduler) => Ok(Holder::Everything),
        (Actor::Token { token, owner }, _) => token_holder(exec, shared, token, owner).await,
        (Actor::User { user }, _) => user_holder(exec, &shared.roles, user).await,
    }
}

/// What an extension's own actor holds: the capabilities its extension registered (their keys
/// start with `<namespace>.`), the install-wide ones on a grant that covers no site and the scoped
/// ones on a grant per site group, so on every site; no leaf action.
fn extension_holder(shared: &Shared, namespace: &str) -> Holder {
    let own: Vec<Capability> = shared
        .roles
        .capabilities()
        .iter()
        .copied()
        .filter(|capability| match capability {
            Capability::Extension(extension) => extension
                .key()
                .strip_prefix(namespace)
                .is_some_and(|rest| rest.starts_with('.')),
            _ => false,
        })
        .collect();
    let grant = |scope: Option<Scope>, capabilities: Vec<Capability>| Grant {
        scope,
        panels: PanelLimit::All,
        leaf_actions: Vec::new(),
        capabilities,
        alt_text: false,
    };
    let (scoped, install_wide): (Vec<Capability>, Vec<Capability>) = own
        .into_iter()
        .partition(|capability| capability.is_scoped());
    let mut grants = vec![grant(None, install_wide)];
    if !scoped.is_empty() {
        grants.extend(shared.sites.groups().iter().map(|group| {
            grant(
                Some(Scope::SiteGroup(group.handle().to_owned())),
                scoped.clone(),
            )
        }));
    }
    Holder::Grants(grants)
}

/// What a user holds: nothing unless the user is `active`; otherwise the assignments whose roles
/// are registered.
pub(super) async fn user_holder(
    exec: &mut Exec<'_>,
    roles: &Roles,
    user: UserId,
) -> Result<Holder, Error> {
    let Some(record) = store::find_user_in(exec, user).await? else {
        return Ok(Holder::Nothing);
    };
    if record.status != UserStatus::Active {
        return Ok(Holder::Nothing);
    }
    let grants = store::assignments_in(exec, user)
        .await?
        .into_iter()
        .filter_map(|assignment| {
            let role = roles.get(&assignment.role)?;
            Some(Grant::of_role(assignment.scope, assignment.panels, role))
        })
        .collect();
    Ok(Holder::Grants(grants))
}

/// What an agent token holds: nothing when its row is gone, belongs to another owner or is expired
/// at the app clock's now, or when its owner holds nothing; else the owner's grants cut down to the
/// token's scopes. The row comes from the dispatch that runs on this task when it loaded it
/// ([`with_loaded_token`]), else from `exec`.
async fn token_holder(
    exec: &mut Exec<'_>,
    shared: &Shared,
    token: TokenId,
    owner: UserId,
) -> Result<Holder, Error> {
    let record = match loaded_token(token) {
        Some(record) => Some(record),
        None => super::token::get_in(exec, token).await?,
    };
    let now = crate::clock::truncate_to_millis(shared.clock.now());
    let Some(record) = record.filter(|record| record.owner == owner && now < record.expires_at)
    else {
        return Ok(Holder::Nothing);
    };
    let Holder::Grants(grants) = user_holder(exec, &shared.roles, owner).await? else {
        return Ok(Holder::Nothing);
    };
    Ok(Holder::Grants(token_grants(
        &grants,
        &record.scopes,
        &shared.sites,
        shared.roles.capabilities(),
    )))
}

/// The grants of an agent token: for every registered site of its scopes and every grant of the
/// owner that covers the site, a grant on that site alone with the owner's panel limit, the leaf
/// actions both allow there (the scopes hold only `view`, `edit`, `publish` and `delete`), and the
/// scoped capabilities of the owner's grant that the scopes justify (`redirects.view` with `view`
/// on the site, `redirects.manage` with `publish`); and one grant that covers no site with the
/// install-wide capabilities the owner holds and the scopes justify (`assets.view` with `view` on
/// some site, `assets.upload` and `assets.edit` with `edit`, `assets.delete` with `delete`).
/// `users.manage`, `audit.view`, `tokens.manage_all` and `trash.empty` are never carried. An
/// extension capability is carried as it was declared: with the leaf action of its `token_with` on
/// the site (scoped) or on some site (install-wide), and never without one.
fn token_grants(
    owner: &[Grant],
    scopes: &TokenScopes,
    sites: &SiteRegistry,
    capabilities: &[Capability],
) -> Vec<Grant> {
    let registered = || scopes.iter().filter(|(site, _)| sites.site(site).is_some());
    let mut grants = Vec::new();
    for (site, actions) in registered() {
        let listed = |action: LeafAction| actions.contains(&action);
        for grant in owner.iter().filter(|grant| grant.covers(site, sites)) {
            let leaf_actions: Vec<LeafAction> = SCOPE_ACTIONS
                .into_iter()
                .filter(|action| listed(*action) && grant.allows(*action))
                .collect();
            let capabilities: Vec<Capability> = grant
                .capabilities
                .iter()
                .copied()
                .filter(|capability| match capability {
                    Capability::RedirectsView => listed(LeafAction::View),
                    Capability::RedirectsManage => listed(LeafAction::Publish),
                    Capability::Extension(extension) if extension.is_scoped() => {
                        extension.token_scope().is_some_and(listed)
                    }
                    _ => false,
                })
                .collect();
            let alt_text = grant.alt_text && listed(LeafAction::Edit);
            if leaf_actions.is_empty() && capabilities.is_empty() && !alt_text {
                continue;
            }
            grants.push(Grant {
                scope: Some(Scope::Site(site.clone())),
                panels: grant.panels.clone(),
                leaf_actions,
                capabilities,
                alt_text,
            });
        }
    }
    let somewhere = |action: LeafAction| registered().any(|(_, actions)| actions.contains(&action));
    let install_wide: Vec<Capability> = capabilities
        .iter()
        .copied()
        .filter(|capability| owner.iter().any(|grant| grant.holds(*capability)))
        .filter(|capability| match capability {
            Capability::AssetsView => somewhere(LeafAction::View),
            Capability::AssetsUpload | Capability::AssetsEdit => somewhere(LeafAction::Edit),
            Capability::AssetsDelete => somewhere(LeafAction::Delete),
            Capability::Extension(extension) if !extension.is_scoped() => {
                extension.token_scope().is_some_and(somewhere)
            }
            _ => false,
        })
        .collect();
    if !install_wide.is_empty() {
        grants.push(Grant {
            scope: None,
            panels: PanelLimit::All,
            leaf_actions: Vec::new(),
            capabilities: install_wide,
            alt_text: false,
        });
    }
    grants
}

tokio::task_local! {
    /// The token row of the dispatch or read that runs on this task, loaded once when the
    /// dispatcher or the read registry authenticated its principal.
    static LOADED_TOKEN: TokenRecord;
}

/// Runs one dispatch or read with the token row that authenticating its principal loaded, so
/// `Access` reads it no second time; `None` (a user or the `system` actor) runs it as it is.
/// The row cannot change during the dispatch: only `RevokeToken` removes a token, and no token
/// may run it.
pub(crate) async fn with_loaded_token<F: Future>(
    token: Option<TokenRecord>,
    operation: F,
) -> F::Output {
    match token {
        Some(token) => LOADED_TOKEN.scope(token, operation).await,
        None => operation.await,
    }
}

/// The token row the dispatch on this task loaded, when it is the row of `token`.
fn loaded_token(token: TokenId) -> Option<TokenRecord> {
    LOADED_TOKEN
        .try_with(|loaded| (loaded.id == token).then(|| loaded.clone()))
        .ok()
        .flatten()
}

/// Whether the assignments hold a capability: a scoped one on the site, an install-wide one
/// anywhere.
fn holds(
    grants: &[Grant],
    capability: Capability,
    site: Option<&str>,
    sites: &SiteRegistry,
) -> bool {
    if capability.is_scoped() {
        site.is_some_and(|site| {
            grants
                .iter()
                .any(|grant| grant.covers(site, sites) && grant.holds(capability))
        })
    } else {
        grants.iter().any(|grant| grant.holds(capability))
    }
}

/// The view filter of a site, over the assignments that cover the site and allow `view`.
fn view_filter(holder: &Holder, site: &str, shared: &Shared) -> ViewFilter {
    let grants = match holder {
        Holder::Everything => return ViewFilter::All,
        Holder::Nothing => return ViewFilter::Nothing,
        Holder::Grants(grants) => grants,
    };
    let viewing: Vec<&Grant> = grants
        .iter()
        .filter(|grant| grant.covers(site, &shared.sites) && grant.allows(LeafAction::View))
        .collect();
    if viewing.is_empty() {
        return ViewFilter::Nothing;
    }
    if viewing.iter().any(|grant| grant.unrestricted()) {
        return ViewFilter::All;
    }
    let group = shared
        .sites
        .group_of(site)
        .map_or("", |group| group.handle());
    ViewFilter::Panels(
        shared
            .schema
            .panels(group)
            .iter()
            .map(|def| def.handle.as_str())
            .filter(|panel| viewing.iter().any(|grant| grant.names(panel)))
            .map(str::to_owned)
            .collect(),
    )
}

/// The read scope of a view filter on a site: `Nothing` is `ReadScope::none()`, `All` one rule
/// over the whole site, `Panels` one rule per panel whose root resolves through `paths` (`None`
/// resolves none).
fn scope_of(
    filter: &ViewFilter,
    site: &str,
    shared: &Shared,
    paths: Option<&StoredPanelPaths>,
) -> ReadScope {
    let rule =
        |include: TreeSet, exclude: Vec<TreeSet>, content_types: Option<Vec<String>>| ScopeRule {
            site: site.to_owned(),
            include,
            exclude,
            content_types,
        };
    let panels = match filter {
        ViewFilter::Nothing => return ReadScope::none(),
        ViewFilter::All => return ReadScope::any_of(vec![rule(TreeSet::All, Vec::new(), None)]),
        ViewFilter::Panels(panels) => panels,
    };
    let (Some(group), Some(paths)) = (
        shared.sites.group_of(site).map(|group| group.handle()),
        paths,
    ) else {
        return ReadScope::none();
    };
    let mut rules = Vec::new();
    for handle in panels {
        let Some(def) = shared
            .schema
            .panels(group)
            .iter()
            .find(|def| def.handle == *handle)
        else {
            continue;
        };
        let Some(resolved) = shared.schema.resolve_panel(group, handle, paths) else {
            continue;
        };
        let content_types = def
            .content_type
            .clone()
            .map(|content_type| vec![content_type]);
        match (def.kind, resolved.root) {
            (PanelKind::Single, Some(PanelRoot::Leaf(root))) => {
                rules.push(rule(TreeSet::Leaf(root), Vec::new(), None));
            }
            (PanelKind::List, Some(PanelRoot::Leaf(root))) => rules.push(rule(
                TreeSet::ChildrenOf(ParentRef::Leaf(root)),
                Vec::new(),
                content_types,
            )),
            (PanelKind::List, Some(PanelRoot::Data)) => rules.push(rule(
                TreeSet::ChildrenOf(ParentRef::DataRoot),
                Vec::new(),
                content_types,
            )),
            (PanelKind::Tree, Some(PanelRoot::Leaf(root))) => rules.push(rule(
                TreeSet::SubtreeOf(root),
                resolved
                    .excluded
                    .iter()
                    .map(|branch| TreeSet::DescendantsOf(branch.leaf))
                    .collect(),
                None,
            )),
            // A root that resolves to nothing gives no rule; a tree or single panel never has
            // `/_data` as its root.
            (_, None) | (PanelKind::Tree | PanelKind::Single, Some(PanelRoot::Data)) => {}
        }
    }
    ReadScope::any_of(rules)
}

/// The sites of a group in group order; none for an unknown group.
fn group_sites(sites: &SiteRegistry, group: &str) -> Vec<String> {
    sites.group(group).map_or_else(Vec::new, |group| {
        group
            .sites()
            .iter()
            .map(|site| site.handle().to_owned())
            .collect()
    })
}

/// The sites a scope covers, in group order; none for an unknown site or group.
fn scope_sites(scope: &Scope, sites: &SiteRegistry) -> Vec<String> {
    match scope {
        Scope::Site(site) => sites
            .site(site)
            .map(|site| vec![site.handle().to_owned()])
            .unwrap_or_default(),
        Scope::SiteGroup(group) => group_sites(sites, group),
    }
}

/// Which assignments could allow a leaf action on a site.
enum Need<'g> {
    /// None covers the site and allows the action.
    No,
    /// One of them has no panel limit.
    Yes,
    /// Only assignments with a panel limit: one of them must name a panel that includes the leaf.
    Panels(Vec<&'g Grant>),
}

fn need<'g>(grants: &'g [Grant], action: LeafAction, site: &str, sites: &SiteRegistry) -> Need<'g> {
    let candidates: Vec<&Grant> = grants
        .iter()
        .filter(|grant| grant.covers(site, sites) && grant.allows(action))
        .collect();
    if candidates.is_empty() {
        Need::No
    } else if candidates.iter().any(|grant| grant.unrestricted()) {
        Need::Yes
    } else {
        Need::Panels(candidates)
    }
}

/// The panels that include the leaves of one call, in one site group: its panel paths are resolved
/// when a panel limit first needs them, and each leaf's panels once.
struct Panels<'a> {
    shared: &'a Shared,
    group: &'a str,
    paths: Option<StoredPanelPaths>,
    including: HashMap<LeafId, Vec<String>>,
}

impl<'a> Panels<'a> {
    fn new(shared: &'a Shared, group: &'a str) -> Panels<'a> {
        Panels {
            shared,
            group,
            paths: None,
            including: HashMap::new(),
        }
    }

    /// The panel check on one site for the leaf at `place`; `None` is a root (the tree root or
    /// `/_data` as a parent), which no panel includes.
    async fn allows(
        &mut self,
        exec: &mut Exec<'_>,
        grants: &[Grant],
        action: LeafAction,
        site: &str,
        place: Option<&LeafPlace<'_>>,
    ) -> Result<bool, Error> {
        match need(grants, action, site, &self.shared.sites) {
            Need::No => Ok(false),
            Need::Yes => Ok(true),
            Need::Panels(candidates) => {
                let Some(place) = place else {
                    return Ok(false);
                };
                let including = self.including(exec, place).await?;
                Ok(candidates
                    .iter()
                    .any(|grant| including.iter().any(|panel| grant.names(panel))))
            }
        }
    }

    /// The handles of the panels of the group that include the leaf (any including panel counts).
    async fn including(
        &mut self,
        exec: &mut Exec<'_>,
        place: &LeafPlace<'_>,
    ) -> Result<&[String], Error> {
        if !self.including.contains_key(&place.id) {
            if self.paths.is_none() {
                self.paths = Some(panel_paths::load(exec, self.group).await?);
            }
            let Some(paths) = &self.paths else {
                return Ok(&[]);
            };
            let handles = self
                .shared
                .schema
                .panels_including(self.group, place, paths)
                .into_iter()
                .map(|def| def.handle.clone())
                .collect();
            self.including.insert(place.id, handles);
        }
        Ok(self.including.get(&place.id).map_or(&[][..], Vec::as_slice))
    }
}

fn permission_denied(
    message: String,
    permission: &str,
    site: Option<&str>,
    reason: Option<&str>,
) -> Error {
    Error::new(
        ErrorKind::PermissionDenied,
        message,
        ErrorData::PermissionDenied {
            permission: Some(permission.to_owned()),
            site: site.map(str::to_owned),
            reason: reason.map(str::to_owned),
        },
    )
}

fn denied_leaf(action: LeafAction, site: &str) -> Error {
    permission_denied(
        format!("The principal may not {action} the leaf on the site {site}."),
        action.as_str(),
        Some(site),
        None,
    )
}

fn denied_subtree(action: LeafAction, site: Option<&str>) -> Error {
    let on = site.map_or_else(String::new, |site| format!(" on the site {site}"));
    permission_denied(
        format!("The principal may not {action} the leaf with its subtree{on}."),
        action.as_str(),
        site,
        None,
    )
}

fn denied_capability(capability: Capability, site: Option<&str>) -> Error {
    let on = site.map_or_else(String::new, |site| format!(" on the site {site}"));
    permission_denied(
        format!("The principal does not hold {capability}{on}."),
        capability.as_str(),
        site,
        None,
    )
}

fn escalation(permission: &str, site: Option<&str>) -> Error {
    let on = site.map_or_else(String::new, |site| format!(" on the site {site}"));
    permission_denied(
        format!("The assignment gives {permission}{on}, which the principal does not hold."),
        permission,
        site,
        Some("escalation"),
    )
}

#[cfg(all(test, feature = "testing"))]
mod kit_tests {
    use super::*;
    use crate::testing::{Fixture, TestApp};

    #[laravel::test]
    async fn the_system_actor_passes_every_check_but_trash_empty() {
        let app = TestApp::fixture(Fixture::Ux).await;
        let access = app.resolve::<Access>();
        let system = Principal::system_cli();
        let leaf = |name: &str| LeafId::from_uuid(app.id(name)).expect("never nil");
        let about = leaf("leaf.about");

        assert_eq!(
            access
                .leaf(&system, LeafAction::Translate, about, "demo-nl")
                .await,
            Ok(())
        );
        // The site must still belong to the leaf's site group.
        assert!(
            access
                .leaf(&system, LeafAction::View, leaf("leaf.bHome"), "demo-en")
                .await
                .is_err()
        );
        assert_eq!(
            access
                .leaf_at(&system, LeafAction::Edit, None, "page", "demo-en")
                .await,
            Ok(())
        );
        assert_eq!(access.update(&system, about, "demo-en", true).await, Ok(()));
        assert_eq!(
            access.subtree_move(&system, about, Some(None)).await,
            Ok(())
        );
        assert_eq!(access.subtree_delete(&system, about).await, Ok(()));
        assert_eq!(
            access
                .capability(&system, Capability::UsersManage, None)
                .await,
            Ok(())
        );
        assert_eq!(
            access
                .capability(&system, Capability::RedirectsManage, Some("brand-b-en"))
                .await,
            Ok(())
        );
        // `trash.empty` is for a user actor only.
        assert!(
            access
                .capability(&system, Capability::TrashEmpty, None)
                .await
                .is_err()
        );
        assert_eq!(access.alt_text(&system, "brand-b-en").await, Ok(()));
        assert_eq!(
            access
                .assignable(
                    &system,
                    &AssignmentInput {
                        role: "administrator".to_owned(),
                        scope: Scope::SiteGroup("demo".to_owned()),
                        panels: PanelLimit::All,
                    },
                )
                .await,
            Ok(())
        );
        assert!(access.can_reference(&system, "brand-b").await);
        assert!(!access.can_reference(&system, "no-such-group").await);
        assert_eq!(
            access.view_filter(&system, "demo-en").await,
            ViewFilter::All
        );
        let summary = access.summary(&system).await;
        assert_eq!(
            summary
                .sites
                .iter()
                .map(|site| site.site.as_str())
                .collect::<Vec<_>>(),
            ["demo-en", "demo-nl", "brand-b-en"]
        );
        assert_eq!(summary.sites[0].leaf_actions, LeafAction::ALL);
        assert_eq!(summary.sites[0].panels.len(), 5);
        assert!(!summary.capabilities.contains(&Capability::TrashEmpty));
        assert!(summary.capabilities.contains(&Capability::UsersManage));

        let mut tx = app.storage().begin().await.expect("a transaction");
        let scope = access.read_scope(&system, "demo-en", &mut tx).await;
        tx.rollback().await.expect("the rollback");
        assert!(scope.is_ok(), "{scope:?}");
    }
}
