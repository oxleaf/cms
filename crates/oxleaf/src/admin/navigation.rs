//! The site's override of the extension groups in the admin's sidebar: their order and which of
//! them stay out of it.

/// The order of the extension groups in the admin's sidebar, and the groups it leaves out: what
/// `Oxleaf::navigation` sets.
///
/// ```ignore
/// ox.navigation(|nav| {
///     nav.order(["shop", "forms"]).hide("newsletter");
/// });
/// ```
///
/// A hidden group only leaves the sidebar: its screens stay reachable by URL and its permissions
/// are unchanged. The boot stops when a namespace is not registered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Navigation {
    order: Vec<&'static str>,
    hidden: Vec<&'static str>,
}

impl Navigation {
    /// The order of the extension groups, by namespace. Namespaces it leaves out follow in
    /// registration order. A second call replaces the first.
    pub fn order(&mut self, namespaces: impl IntoIterator<Item = &'static str>) -> &mut Self {
        self.order = namespaces.into_iter().collect();
        self
    }

    /// Hides a whole group (a namespace) from the sidebar.
    pub fn hide(&mut self, namespace: &'static str) -> &mut Self {
        if !self.hidden.contains(&namespace) {
            self.hidden.push(namespace);
        }
        self
    }

    /// The first namespace `order` or `hide` names that `registered` does not know.
    pub(crate) fn unknown(&self, registered: impl Fn(&str) -> bool) -> Option<&'static str> {
        self.order
            .iter()
            .chain(&self.hidden)
            .find(|namespace| !registered(namespace))
            .copied()
    }

    /// The groups, given in registration order with their namespaces, without the hidden ones
    /// and in the order of `order`, the others after them in registration order.
    pub(crate) fn arrange<T>(&self, groups: Vec<(&str, T)>) -> Vec<T> {
        let mut kept: Vec<(usize, usize, T)> = groups
            .into_iter()
            .enumerate()
            .filter(|(_, (namespace, _))| !self.hidden.contains(namespace))
            .map(|(registered, (namespace, group))| {
                let rank = self
                    .order
                    .iter()
                    .position(|ordered| *ordered == namespace)
                    .unwrap_or(usize::MAX);
                (rank, registered, group)
            })
            .collect();
        kept.sort_by_key(|(rank, registered, _)| (*rank, *registered));
        kept.into_iter().map(|(_, _, group)| group).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_groups_come_first_and_hidden_ones_go() {
        let groups = || vec![("shop", 1), ("zeta", 2), ("forms", 3)];
        assert_eq!(Navigation::default().arrange(groups()), vec![1, 2, 3]);
        let mut nav = Navigation::default();
        nav.order(["forms", "zeta"]);
        assert_eq!(nav.arrange(groups()), vec![3, 2, 1]);
        nav.hide("zeta");
        assert_eq!(nav.arrange(groups()), vec![3, 1]);
        assert_eq!(nav.unknown(|namespace| namespace != "zeta"), Some("zeta"));
        assert_eq!(nav.unknown(|_| true), None);
    }
}
