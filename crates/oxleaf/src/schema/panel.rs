//! Panels: the definition API a site uses in `src/oxleaf.rs`, the panels in the description, their
//! boot validation, and resolving and including.
//!
//! ```ignore
//! group.panels("Content", [
//!     Panel::tree("Pages").from("/").exclude(["/news"]),
//!     Panel::list(Label::new("News").with("nl", "Nieuws"))
//!         .from("/news").content_type::<Article>().sort_by("-published_at"),
//! ]);
//! ```

use super::ContentType;
use super::description::{
    FieldDef, FieldKind, PanelDef, PanelKind, PanelSection, SchemaDescription,
};
use super::error::{PanelError, SchemaError};
use super::label::Label;
use crate::id::LeafId;
use crate::site::{SiteGroupBuilder, is_type_handle};

/// The path of the `/_data` system node, under which the non-routable leaves that no page owns
/// live.
const DATA_ROOT: &str = "/_data";

/// The column and sort key that mean the leaf's title, whatever the handle of its title field.
const TITLE: &str = "title";

/// The column that means the leaf's status on the site.
const STATUS: &str = "status";

/// The default columns of a list panel.
const DEFAULT_COLUMNS: [&str; 2] = [TITLE, STATUS];

/// A panel: a code-defined view over the tree of one site group, shown in the admin sidebar. One
/// builder type for the three kinds; it is handed to the site group with
/// [`SiteGroupBuilder::panels`].
///
/// The builder only collects what the registration says. Calling an option twice keeps the last
/// value; an option of another kind or a missing option is found by the boot validation, never by a
/// panic.
#[derive(Clone, PartialEq, Eq, Debug)]
#[must_use = "a panel does nothing until it is handed to `group.panels`"]
pub struct Panel {
    kind: PanelKind,
    name: Label,
    handle: Option<String>,
    from: Option<String>,
    /// The handle of the content type.
    content_type: Option<String>,
    sort_by: Option<String>,
    columns: Option<Vec<String>>,
    exclude: Option<Vec<String>>,
    leaf: Option<String>,
}

impl Panel {
    fn new(kind: PanelKind, name: Label) -> Panel {
        Panel {
            kind,
            name,
            handle: None,
            from: None,
            content_type: None,
            sort_by: None,
            columns: None,
            exclude: None,
            leaf: None,
        }
    }

    /// A list panel: the direct children of `from` that have one content type, as a table.
    pub fn list(name: impl Into<Label>) -> Panel {
        Panel::new(PanelKind::List, name.into())
    }

    /// A tree panel: the subtree of the leaf at `from`.
    pub fn tree(name: impl Into<Label>) -> Panel {
        Panel::new(PanelKind::Tree, name.into())
    }

    /// A single panel: one leaf.
    pub fn single(name: impl Into<Label>) -> Panel {
        Panel::new(PanelKind::Single, name.into())
    }

    /// The panel's handle, unique within its site group. Default: derived from the English name
    /// ("Main menu" becomes `main-menu`). Every kind.
    pub fn handle(mut self, handle: &str) -> Panel {
        self.handle = Some(handle.to_owned());
        self
    }

    /// The parent whose direct children a list panel lists (a leaf's path, or `/_data`), or the
    /// leaf that is a tree panel's root. A path literal.
    pub fn from(mut self, path: &str) -> Panel {
        self.from = Some(path.to_owned());
        self
    }

    /// The one content type a list panel lists.
    pub fn content_type<T: ContentType>(mut self) -> Panel {
        self.content_type = Some(T::HANDLE.to_owned());
        self
    }

    /// A list panel's default sort: `title` or the handle of an indexed field of its content
    /// type, with `-` in front for descending. Default: `title`.
    pub fn sort_by(mut self, key: &str) -> Panel {
        self.sort_by = Some(key.to_owned());
        self
    }

    /// A list panel's columns in order: `title`, `status`, or the handle of a top-level field of
    /// its content type. Default: `["title", "status"]`.
    pub fn columns<I, S>(mut self, columns: I) -> Panel
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.columns = Some(columns.into_iter().map(Into::into).collect());
        self
    }

    /// The leaves under a tree panel's root whose descendants the tree does not show. Path
    /// literals.
    pub fn exclude<I, S>(mut self, paths: I) -> Panel
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.exclude = Some(paths.into_iter().map(Into::into).collect());
        self
    }

    /// The one leaf a single panel opens. A path literal.
    pub fn leaf(mut self, path: &str) -> Panel {
        self.leaf = Some(path.to_owned());
        self
    }

    /// The handle: the declared one, else the one derived from the English name.
    fn resolved_handle(&self) -> String {
        self.handle
            .clone()
            .unwrap_or_else(|| derive_handle(self.name.en()))
    }

    /// The panel as the description holds it, with the defaults: a list panel sorts by `title` and
    /// shows the columns `title` and `status` unless it declares others.
    fn to_def(&self) -> PanelDef {
        let list = self.kind == PanelKind::List;
        PanelDef {
            handle: self.resolved_handle(),
            kind: self.kind,
            label: self.name.clone(),
            from: self.from.clone(),
            content_type: self.content_type.clone(),
            sort: match &self.sort_by {
                Some(key) => Some(key.clone()),
                None if list => Some(TITLE.to_owned()),
                None => None,
            },
            columns: match &self.columns {
                Some(columns) => columns.clone(),
                None if list => DEFAULT_COLUMNS.map(str::to_owned).to_vec(),
                None => Vec::new(),
            },
            exclude: self.exclude.clone().unwrap_or_default(),
            leaf: self.leaf.clone(),
        }
    }

    /// The reasons why this panel is invalid, apart from its handle, in a fixed order: missing
    /// options, options of another kind, paths, `/_data`, excluded paths outside `from`, then for a
    /// list its content type, routability, columns and sort key.
    fn reasons(&self, description: &SchemaDescription, reasons: &mut Vec<PanelError>) {
        let mut push = |reason: PanelError| {
            if !reasons.contains(&reason) {
                reasons.push(reason);
            }
        };
        let kind = self.kind;

        let required: Vec<(&'static str, bool)> = match kind {
            PanelKind::List => vec![
                ("from", self.from.is_some()),
                ("content_type", self.content_type.is_some()),
            ],
            PanelKind::Tree => vec![("from", self.from.is_some())],
            PanelKind::Single => vec![("leaf", self.leaf.is_some())],
        };
        for (option, set) in required {
            if !set {
                push(PanelError::MissingOption(option));
            }
        }

        let options: [(&'static str, bool, bool); 6] = [
            ("from", self.from.is_some(), kind != PanelKind::Single),
            (
                "content_type",
                self.content_type.is_some(),
                kind == PanelKind::List,
            ),
            ("sort_by", self.sort_by.is_some(), kind == PanelKind::List),
            ("columns", self.columns.is_some(), kind == PanelKind::List),
            ("exclude", self.exclude.is_some(), kind == PanelKind::Tree),
            ("leaf", self.leaf.is_some(), kind == PanelKind::Single),
        ];
        for (option, set, allowed) in options {
            if set && !allowed {
                push(PanelError::OptionNotAllowed(option));
            }
        }

        let from = self.from.as_deref().filter(|_| kind != PanelKind::Single);
        let leaf = self.leaf.as_deref().filter(|_| kind == PanelKind::Single);
        let exclude: &[String] = match (&self.exclude, kind) {
            (Some(paths), PanelKind::Tree) => paths,
            _ => &[],
        };
        let excluded = exclude.iter().map(String::as_str);
        for path in from.into_iter().chain(leaf).chain(excluded.clone()) {
            if !is_path_literal(path) {
                push(PanelError::InvalidPath(path.to_owned()));
            }
        }

        // `/_data` is only ever the `from` of a list panel.
        let tree_from_data = kind == PanelKind::Tree && from == Some(DATA_ROOT);
        if tree_from_data || leaf == Some(DATA_ROOT) || excluded.clone().any(|p| p == DATA_ROOT) {
            push(PanelError::DataRootNotAllowed);
        }

        if let Some(from) = from
            .filter(|from| kind == PanelKind::Tree && is_path_literal(from) && *from != DATA_ROOT)
        {
            for path in excluded.filter(|path| is_path_literal(path) && *path != DATA_ROOT) {
                if !is_below(path, from) {
                    push(PanelError::ExcludeOutsideFrom(path.to_owned()));
                }
            }
        }

        if kind != PanelKind::List {
            return;
        }
        let Some(handle) = &self.content_type else {
            return;
        };
        let Some(content_type) = description.content_type(handle) else {
            push(PanelError::UnknownContentType(handle.clone()));
            return;
        };

        if let Some(from) = from.filter(|from| is_path_literal(from))
            && content_type.routable
            && is_under_data(from)
        {
            push(PanelError::RoutabilityMismatch);
        }

        if let Some(columns) = &self.columns {
            for (index, column) in columns.iter().enumerate() {
                if columns[..index].contains(column) {
                    push(PanelError::DuplicateColumn(column.clone()));
                } else if column == TITLE || column == STATUS {
                    // The leaf's title and status, whatever fields the content type has.
                } else {
                    match content_type.field(column) {
                        None => push(PanelError::UnknownColumn(column.clone())),
                        Some(field) if !is_column_type(&field.kind) => {
                            push(PanelError::ColumnNotAllowed(column.clone()));
                        }
                        Some(_) => {}
                    }
                }
            }
        }

        if let Some(key) = &self.sort_by {
            let field = key.strip_prefix('-').unwrap_or(key);
            let allowed = field == TITLE
                || content_type
                    .field(field)
                    .is_some_and(|def| def.indexed && is_sort_type(&def.kind));
            if !allowed {
                push(PanelError::SortNotAllowed(field.to_owned()));
            }
        }
    }
}

/// The panels of one `group.panels(heading, panels)` call, as the registration gives them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct DeclaredSection {
    pub(crate) heading: Label,
    pub(crate) panels: Vec<Panel>,
}

impl DeclaredSection {
    pub(crate) fn new(heading: Label, panels: Vec<Panel>) -> DeclaredSection {
        DeclaredSection { heading, panels }
    }
}

/// The panel sections of a site group as the description holds them, in the order of its
/// `panels` calls.
pub(crate) fn sections(group: &SiteGroupBuilder) -> Vec<PanelSection> {
    group
        .panel_sections()
        .iter()
        .map(|section| PanelSection {
            heading: section.heading.clone(),
            panels: section.panels.iter().map(Panel::to_def).collect(),
        })
        .collect()
}

/// The boot validation of panels: every invalid panel of every site group, in declaration order, as
/// `SchemaError::Panel`. `panel` names the handle, or the English name when the panel has no valid
/// handle.
pub(crate) fn check(
    groups: &[SiteGroupBuilder],
    description: &SchemaDescription,
    errors: &mut Vec<SchemaError>,
) {
    for group in groups {
        let mut handles: Vec<String> = Vec::new();
        for panel in group
            .panel_sections()
            .iter()
            .flat_map(|section| &section.panels)
        {
            let mut reasons = Vec::new();
            let handle = panel.resolved_handle();
            let valid = is_type_handle(&handle);
            if !valid {
                reasons.push(PanelError::InvalidHandle);
            } else if handles.contains(&handle) {
                reasons.push(PanelError::DuplicateHandle);
            } else {
                handles.push(handle.clone());
            }
            panel.reasons(description, &mut reasons);

            let name = if valid {
                handle
            } else {
                panel.name.en().to_owned()
            };
            errors.extend(reasons.into_iter().map(|reason| SchemaError::Panel {
                site_group: group.handle().to_owned(),
                panel: name.clone(),
                reason,
            }));
        }
    }
}

/// The handle derived from a panel's English name: lowercase it, turn every run of characters
/// outside `a-z0-9` into one `-`, and strip `-` from both ends.
fn derive_handle(name: &str) -> String {
    let mut handle = String::new();
    for character in name.to_lowercase().chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() {
            handle.push(character);
        } else if !handle.ends_with('-') {
            handle.push('-');
        }
    }
    handle.trim_matches('-').to_owned()
}

/// A path literal: starts with `/`, has no empty segment, does not end with `/` unless it is
/// exactly `/`, and contains no whitespace, `?` or `#`.
pub(crate) fn is_path_literal(path: &str) -> bool {
    if path == "/" {
        return true;
    }
    path.starts_with('/')
        && !path.ends_with('/')
        && !path.contains("//")
        && !path
            .chars()
            .any(|character| character.is_whitespace() || character == '?' || character == '#')
}

/// Whether a path is `/_data` or a path below it: where the non-routable leaves that no page owns
/// live.
fn is_under_data(path: &str) -> bool {
    path == DATA_ROOT
        || path
            .strip_prefix(DATA_ROOT)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether `path` names a leaf strictly below the leaf at `from`. The home leaf at `/` has every
/// routable leaf below it; the leaves under `/_data` hang under the system node, not under it.
fn is_below(path: &str, from: &str) -> bool {
    if from == "/" {
        return path != "/" && !is_under_data(path);
    }
    path.strip_prefix(from)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The field types a column may have: text, number, boolean, date-time, email, select, multi-select
/// or single relation.
fn is_column_type(kind: &FieldKind) -> bool {
    match kind {
        FieldKind::Text { .. }
        | FieldKind::Number { .. }
        | FieldKind::Boolean
        | FieldKind::DateTime { .. }
        | FieldKind::Email
        | FieldKind::Select { .. }
        | FieldKind::MultiSelect { .. } => true,
        FieldKind::Relation { multiple, .. } => !multiple,
        _ => false,
    }
}

/// The field types a sort key field may have: text, number, boolean, date-time, email, select or
/// single relation.
fn is_sort_type(kind: &FieldKind) -> bool {
    !matches!(kind, FieldKind::MultiSelect { .. }) && is_column_type(kind)
}

/// Whether a field gets a filter in a list panel: an indexed select or an indexed single relation.
fn is_filter(field: &FieldDef) -> bool {
    field.indexed
        && match &field.kind {
            FieldKind::Select { .. } => true,
            FieldKind::Relation { multiple, .. } => !multiple,
            _ => false,
        }
}

impl PanelDef {
    /// The sortable columns of a list panel, in column order: `title`, and every column field that
    /// a sort key may name (indexed, of a sortable type). The layer below the admin's sortable
    /// table headers.
    #[must_use]
    pub fn sortable_columns<'a>(&'a self, schema: &'a SchemaDescription) -> Vec<&'a str> {
        let content_type = self
            .content_type
            .as_deref()
            .and_then(|handle| schema.content_type(handle));
        self.columns
            .iter()
            .filter(|column| {
                *column == TITLE
                    || (*column != STATUS
                        && content_type
                            .and_then(|def| def.field(column))
                            .is_some_and(|field| field.indexed && is_sort_type(&field.kind)))
            })
            .map(String::as_str)
            .collect()
    }

    /// The column fields of a list panel that get a filter, in column order: the indexed selects
    /// and indexed single relations.
    #[must_use]
    pub fn filter_fields<'a>(&'a self, schema: &'a SchemaDescription) -> Vec<&'a FieldDef> {
        let Some(content_type) = self
            .content_type
            .as_deref()
            .and_then(|handle| schema.content_type(handle))
        else {
            return Vec::new();
        };
        self.columns
            .iter()
            .filter(|column| *column != TITLE && *column != STATUS)
            .filter_map(|column| content_type.field(column))
            .filter(|field| is_filter(field))
            .collect()
    }
}

/// Finds the leaf at a path of a site group: implemented over the stored tree.
pub trait PanelPaths {
    /// The leaf, not in the trash, whose path on the first site of the group is `path`.
    fn leaf_at(&self, site_group: &str, path: &str) -> Option<LeafId>;
}

/// The root of a resolved panel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PanelRoot {
    /// The leaf the panel's path resolves to.
    Leaf(LeafId),
    /// The `/_data` system node.
    Data,
}

/// An excluded leaf of a tree panel: the admin shows its row without an expand control, and with
/// "Open in {panel}" when another panel lists its children.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ExcludedBranch {
    /// The excluded leaf.
    pub leaf: LeafId,
    /// The handle of the first other list or tree panel of the group, in declaration order,
    /// whose `from` resolves to the same leaf.
    pub children_panel: Option<String>,
}

/// A panel's paths resolved to leaves when the panel is read.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResolvedPanel {
    /// `None` when the panel's path resolves to nothing: the panel then includes no leaf.
    pub root: Option<PanelRoot>,
    /// A tree panel's excluded paths that resolve to a leaf, in the order of its `exclude`; empty
    /// for the other kinds.
    pub excluded: Vec<ExcludedBranch>,
}

/// Where a leaf sits in its tree.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LeafPlace<'a> {
    /// The leaf.
    pub id: LeafId,
    /// The handle of the leaf's content type.
    pub content_type: &'a str,
    /// The parent first, then upwards; without the system node.
    pub ancestors: &'a [LeafId],
    /// True when the topmost ancestor (or the leaf itself) sits directly under `/_data`.
    pub under_data: bool,
}

impl SchemaDescription {
    /// Resolves a panel's paths to leaves: its root, and for a tree panel its excluded branches.
    /// `None` when the site group has no panel with this handle.
    #[must_use]
    pub fn resolve_panel(
        &self,
        site_group: &str,
        panel: &str,
        paths: &dyn PanelPaths,
    ) -> Option<ResolvedPanel> {
        self.panel(site_group, panel)
            .map(|def| self.resolve(site_group, def, paths))
    }

    /// Whether a panel includes a leaf (panel inclusion): false for a panel the site group does not
    /// have and for a panel whose root resolved to nothing.
    #[must_use]
    pub fn panel_includes(
        &self,
        site_group: &str,
        panel: &str,
        resolved: &ResolvedPanel,
        leaf: &LeafPlace<'_>,
    ) -> bool {
        self.panel(site_group, panel)
            .is_some_and(|def| includes(def, resolved, leaf))
    }

    /// Every panel of the group that includes the leaf, in declaration order. The leaf belongs to
    /// the first.
    #[must_use]
    pub fn panels_including(
        &self,
        site_group: &str,
        leaf: &LeafPlace<'_>,
        paths: &dyn PanelPaths,
    ) -> Vec<&PanelDef> {
        self.panels(site_group)
            .iter()
            .filter(|def| includes(def, &self.resolve(site_group, def, paths), leaf))
            .collect()
    }

    /// The panel of a site group with this handle.
    fn panel(&self, site_group: &str, handle: &str) -> Option<&PanelDef> {
        self.panels(site_group)
            .iter()
            .find(|def| def.handle == handle)
    }

    fn resolve(&self, site_group: &str, def: &PanelDef, paths: &dyn PanelPaths) -> ResolvedPanel {
        let leaf_at = |path: Option<&str>| path.and_then(|path| paths.leaf_at(site_group, path));
        let root = match def.kind {
            PanelKind::List if def.from.as_deref() == Some(DATA_ROOT) => Some(PanelRoot::Data),
            PanelKind::List | PanelKind::Tree => leaf_at(def.from.as_deref()).map(PanelRoot::Leaf),
            PanelKind::Single => leaf_at(def.leaf.as_deref()).map(PanelRoot::Leaf),
        };
        let excluded = if def.kind == PanelKind::Tree {
            def.exclude
                .iter()
                .filter_map(|path| paths.leaf_at(site_group, path))
                .map(|leaf| ExcludedBranch {
                    leaf,
                    children_panel: self
                        .panels(site_group)
                        .iter()
                        .find(|other| {
                            matches!(other.kind, PanelKind::List | PanelKind::Tree)
                                && other.handle != def.handle
                                && other.from.as_deref() != Some(DATA_ROOT)
                                && leaf_at(other.from.as_deref()) == Some(leaf)
                        })
                        .map(|other| other.handle.clone()),
                })
                .collect()
        } else {
            Vec::new()
        };
        ResolvedPanel { root, excluded }
    }
}

/// Panel inclusion.
fn includes(def: &PanelDef, resolved: &ResolvedPanel, leaf: &LeafPlace<'_>) -> bool {
    match (def.kind, resolved.root) {
        (_, None) => false,
        (PanelKind::Single, Some(PanelRoot::Leaf(root))) => leaf.id == root,
        (PanelKind::List, Some(root)) => {
            def.content_type.as_deref() == Some(leaf.content_type)
                && match root {
                    PanelRoot::Leaf(root) => leaf.ancestors.first() == Some(&root),
                    PanelRoot::Data => leaf.ancestors.is_empty() && leaf.under_data,
                }
        }
        (PanelKind::Tree, Some(PanelRoot::Leaf(root))) => {
            (leaf.id == root || leaf.ancestors.contains(&root))
                && !resolved
                    .excluded
                    .iter()
                    .any(|branch| leaf.ancestors.contains(&branch.leaf))
        }
        // A tree or single panel never has `/_data` as its root.
        (PanelKind::Tree | PanelKind::Single, Some(PanelRoot::Data)) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_is_derived_from_the_english_name() {
        assert_eq!(derive_handle("Main menu"), "main-menu");
        assert_eq!(derive_handle("News"), "news");
        assert_eq!(derive_handle("  Pages & posts!  "), "pages-posts");
        assert_eq!(derive_handle("Categorieën"), "categorie-n");
        assert_eq!(derive_handle("Top 10"), "top-10");
        assert_eq!(derive_handle("---"), "");
    }

    #[test]
    fn path_literals_follow_section_3_5() {
        for path in ["/", "/news", "/a/b", "/_data", "/_data/settings"] {
            assert!(is_path_literal(path), "{path}");
        }
        for path in [
            "", "news", "/news/", "//", "/a//b", "/a b", "/a?b", "/a#b", "/a\tb",
        ] {
            assert!(!is_path_literal(path), "{path}");
        }
    }

    #[test]
    fn below_follows_the_segments_of_the_tree() {
        assert!(is_below("/news", "/"));
        assert!(is_below("/a/b", "/a"));
        assert!(is_below("/a/b/c", "/a"));
        assert!(!is_below("/a", "/a"));
        assert!(!is_below("/ab", "/a"));
        assert!(!is_below("/b/c", "/a"));
        assert!(!is_below("/", "/"));
        // `/_data` hangs under its system node, not under the home leaf.
        assert!(!is_below("/_data/settings", "/"));
        assert!(is_below("/_data/settings/x", "/_data/settings"));
    }

    #[test]
    fn under_data_means_the_system_node_or_below_it() {
        assert!(is_under_data("/_data"));
        assert!(is_under_data("/_data/settings"));
        assert!(!is_under_data("/_database"));
        assert!(!is_under_data("/"));
        assert!(!is_under_data("/people"));
    }

    #[test]
    fn a_list_panel_gets_the_defaults_and_the_others_none() {
        let list = Panel::list("People").from("/_data").to_def();
        let tree = Panel::tree("Pages").from("/").to_def();
        let single = Panel::single("Main menu").leaf("/_data/main-menu").to_def();

        assert_eq!(list.sort.as_deref(), Some("title"));
        assert_eq!(list.columns, ["title", "status"]);
        assert_eq!(list.exclude, Vec::<String>::new());
        assert_eq!(tree.sort, None);
        assert!(tree.columns.is_empty());
        assert_eq!(single.handle, "main-menu");
        assert_eq!(single.sort, None);
        assert!(single.columns.is_empty());
    }

    #[test]
    fn the_last_value_of_an_option_wins() {
        let def = Panel::list("A")
            .handle("first")
            .handle("second")
            .from("/a")
            .from("/b")
            .sort_by("x")
            .sort_by("-title")
            .columns(["title"])
            .columns(["status"])
            .to_def();

        assert_eq!(def.handle, "second");
        assert_eq!(def.from.as_deref(), Some("/b"));
        assert_eq!(def.sort.as_deref(), Some("-title"));
        assert_eq!(def.columns, ["status"]);
    }
}
