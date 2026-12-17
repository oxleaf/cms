//! The descriptions of admin screens: a [`Resource`] (a table, an optional form, an optional
//! detail and their controls) and a [`LeafSlot`] (a tab or card on the edit screen of a leaf).
//!
//! An extension registers them in its `register` with `ExtensionBuilder::resource` and
//! `ExtensionBuilder::leaf_slot`; their handle is `<namespace>.<name>`. Oxleaf's own screens for
//! users, roles, agent tokens, the audit log, redirects and the trash are built with the same
//! types. Only the admin's own bundle renders a description: it holds data, never code, and every
//! text is rendered as text.

use serde_json::{Map, Value, json};

pub use crate::action::Permission;
use crate::audit::TargetKind;
use crate::schema::{FieldType, Label, LinkType};

// --- texts ---

/// A displayed string in English and Dutch: an `(English, Dutch)` pair, or a [`Label`] that has
/// `nl` (a `Label` without it stops the boot). Only Oxleaf's own descriptions name a key of the
/// admin's catalogue.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    body: TextBody,
    args: Vec<(&'static str, TextArg)>,
}

#[derive(Clone, Debug, PartialEq)]
enum TextBody {
    Key(&'static str),
    Pair { en: String, nl: Option<String> },
}

#[derive(Clone, Debug, PartialEq)]
enum TextArg {
    Ref(Ref),
    Singular,
}

impl Text {
    /// The English text; for a catalogue key, the key.
    #[must_use]
    pub fn en(&self) -> &str {
        match &self.body {
            TextBody::Key(key) => key,
            TextBody::Pair { en, .. } => en,
        }
    }

    /// The Dutch text, when there is one; `None` for a catalogue key.
    #[must_use]
    pub fn nl(&self) -> Option<&str> {
        match &self.body {
            TextBody::Key(_) => None,
            TextBody::Pair { nl, .. } => nl.as_deref(),
        }
    }

    /// An ICU argument of the text whose value the renderer takes from `value`.
    #[must_use]
    pub fn arg(mut self, name: &'static str, value: Ref) -> Text {
        self.args.push((name, TextArg::Ref(value)));
        self
    }

    /// A key of the admin's catalogue.
    pub(crate) fn key(key: &'static str) -> Text {
        Text {
            body: TextBody::Key(key),
            args: Vec::new(),
        }
    }

    /// An argument that stands for the resource's singular label.
    pub(crate) fn singular(mut self, name: &'static str) -> Text {
        self.args.push((name, TextArg::Singular));
        self
    }

    /// The text as the description's JSON holds it.
    pub(crate) fn json(&self, cx: &Cx<'_>) -> Value {
        let mut out = Map::new();
        match (&self.body, cx.language) {
            (TextBody::Key(key), _) => {
                out.insert("key".into(), json!(key));
            }
            (TextBody::Pair { en, nl }, None) => {
                out.insert("text".into(), json!({ "en": en, "nl": nl }));
            }
            (TextBody::Pair { en, nl }, Some(language)) => {
                let text = match (language, nl) {
                    ("nl", Some(nl)) => nl,
                    _ => en,
                };
                out.insert("text".into(), json!(text));
            }
        }
        if !self.args.is_empty() {
            let mut args = Map::new();
            for (name, arg) in &self.args {
                let value = match arg {
                    TextArg::Ref(value) => value.json(),
                    TextArg::Singular => json!({ "singular": true }),
                };
                args.insert((*name).to_owned(), value);
            }
            out.insert("args".into(), Value::Object(args));
        }
        Value::Object(out)
    }
}

impl From<(&'static str, &'static str)> for Text {
    fn from((en, nl): (&'static str, &'static str)) -> Text {
        Text {
            body: TextBody::Pair {
                en: en.to_owned(),
                nl: Some(nl.to_owned()),
            },
            args: Vec::new(),
        }
    }
}

impl From<Label> for Text {
    fn from(label: Label) -> Text {
        let nl = label
            .languages()
            .find(|(language, _)| *language == "nl")
            .map(|(_, text)| text.to_owned());
        Text {
            body: TextBody::Pair {
                en: label.en().to_owned(),
                nl,
            },
            args: Vec::new(),
        }
    }
}

/// The action metadata used to build a control.
#[derive(Clone, Debug)]
pub(crate) struct ActionFacts {
    pub(crate) needs: Vec<String>,
    pub(crate) user_only: bool,
    pub(crate) destructive: bool,
}

/// The badges of a member's values: value, tone and text.
pub(crate) type Tones = Vec<(&'static str, Tone, Text)>;

/// How a description is written as JSON: with its texts resolved to a language, or unresolved
/// (the canonical form the admin version hashes), and with the facts of the actions it names.
pub(crate) struct Cx<'a> {
    /// The language texts resolve to; `None` writes them unresolved.
    pub(crate) language: Option<&'a str>,
    /// The facts of an action, by wire name.
    pub(crate) action: &'a dyn Fn(&str) -> Option<ActionFacts>,
    /// The wire values of an enumeration family, in declaration order.
    pub(crate) enums: &'a dyn Fn(&str) -> Vec<Value>,
}

/// The wire form of a permission: `leaf:<action>`, `capability:<key>` or `self`.
pub(crate) fn permission_wire(permission: &Permission) -> String {
    match permission {
        Permission::Leaf(action) => format!("leaf:{action}"),
        Permission::Capability(capability) => format!("capability:{}", capability.as_str()),
        Permission::SelfService => "self".to_owned(),
    }
}

fn opt_text(text: Option<&Text>, cx: &Cx<'_>) -> Value {
    text.map_or(Value::Null, |text| text.json(cx))
}

// --- value references and conditions ---

/// Where a value comes from; the renderer resolves it when it needs it.
#[derive(Clone, Debug, PartialEq)]
pub enum Ref {
    /// A member of the table row.
    Row(&'static str),
    /// A member of the detail record.
    Record(&'static str),
    /// A member of the input the control sent.
    Input(&'static str),
    /// A member of the action's output.
    Output(&'static str),
    /// A member of the screen's data (`rows.total`).
    Data(&'static str),
    /// A path parameter of the screen (`id`).
    Param(&'static str),
    /// The signed-in user's identifier.
    CurrentUser,
    /// The current site's handle.
    CurrentSite,
    /// In a leaf slot: the leaf's identifier.
    SlotLeaf,
    /// In a leaf slot: the site of the edit screen.
    SlotSite,
    /// A literal.
    Value(Value),
}

impl Ref {
    pub(crate) fn json(&self) -> Value {
        match self {
            Ref::Row(path) => json!({ "row": path }),
            Ref::Record(path) => json!({ "record": path }),
            Ref::Input(key) => json!({ "input": key }),
            Ref::Output(path) => json!({ "output": path }),
            Ref::Data(path) => json!({ "data": path }),
            Ref::Param(name) => json!({ "param": name }),
            Ref::CurrentUser => json!({ "ctx": "user" }),
            Ref::CurrentSite => json!({ "ctx": "site" }),
            Ref::SlotLeaf => json!({ "slot": "leaf" }),
            Ref::SlotSite => json!({ "slot": "site" }),
            Ref::Value(value) => json!({ "value": value }),
        }
    }
}

/// A condition that shows, hides or disables a control or a badge; never an authorization.
#[derive(Clone, Debug, PartialEq)]
pub enum Cond {
    /// The value equals the literal.
    Eq(Ref, Value),
    /// The value differs from the literal.
    Ne(Ref, Value),
    /// The value is one of the literals.
    In(Ref, Vec<Value>),
    /// The value is `null` or missing.
    Null(Ref),
    /// The value is present and not `null`.
    NotNull(Ref),
    /// The value is the signed-in user's identifier.
    IsCurrentUser(Ref),
    /// The condition does not hold.
    Not(Box<Cond>),
    /// Every condition holds.
    All(Vec<Cond>),
}

impl Cond {
    pub(crate) fn json(&self) -> Value {
        match self {
            Cond::Eq(value, literal) => json!({ "eq": [value.json(), literal] }),
            Cond::Ne(value, literal) => json!({ "ne": [value.json(), literal] }),
            Cond::In(value, literals) => json!({ "in": [value.json(), literals] }),
            Cond::Null(value) => json!({ "null": value.json() }),
            Cond::NotNull(value) => json!({ "not_null": value.json() }),
            Cond::IsCurrentUser(value) => json!({ "current_user": value.json() }),
            Cond::Not(cond) => json!({ "not": cond.json() }),
            Cond::All(conds) => json!({ "all": conds.iter().map(Cond::json).collect::<Vec<_>>() }),
        }
    }
}

// --- the resource ---

/// An admin screen family: its records in a table, and optionally a create form and a detail.
#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    pub(crate) name: &'static str,
    pub(crate) label: Text,
    pub(crate) singular: Option<Text>,
    pub(crate) needs: Vec<Permission>,
    pub(crate) nav: bool,
    pub(crate) record_key: &'static str,
    pub(crate) title: Option<&'static str>,
    pub(crate) audit_target: Option<TargetKind>,
    pub(crate) index: Option<Table>,
    pub(crate) create: Option<Form>,
    pub(crate) detail: Option<Detail>,
    pub(crate) core: Option<Core>,
}

/// What only a core resource has: its fixed screens, paths and fault target.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Core {
    /// Whether the resource is per site (`redirects`).
    pub(crate) site: bool,
    /// The screen names of the index, create and detail views.
    pub(crate) screens: [Option<&'static str>; 3],
    /// The admin paths of the index, create and detail views.
    pub(crate) paths: [Option<&'static str>; 3],
    /// The fault target of the loaders.
    pub(crate) fault: Option<&'static str>,
}

impl Resource {
    /// A resource named `name` (lowercase kebab-case), labelled `label`.
    #[must_use]
    pub fn new(name: &'static str, label: impl Into<Text>) -> Resource {
        Resource {
            name,
            label: label.into(),
            singular: None,
            needs: Vec::new(),
            nav: true,
            record_key: "id",
            title: None,
            audit_target: None,
            index: None,
            create: None,
            detail: None,
            core: None,
        }
    }

    /// The label of one record; the label by default.
    #[must_use]
    pub fn singular(mut self, label: impl Into<Text>) -> Resource {
        self.singular = Some(label.into());
        self
    }

    /// Any one of these lets a principal see the resource.
    #[must_use]
    pub fn needs(mut self, any_of: impl IntoIterator<Item = Permission>) -> Resource {
        self.needs.extend(any_of);
        self
    }

    /// Whether the sidebar links the resource; `true` by default.
    #[must_use]
    pub fn nav(mut self, shown: bool) -> Resource {
        self.nav = shown;
        self
    }

    /// The record member that identifies a row; `id` by default.
    #[must_use]
    pub fn record_key(mut self, member: &'static str) -> Resource {
        self.record_key = member;
        self
    }

    /// The record member shown as the detail's heading and breadcrumb; required with `detail`.
    #[must_use]
    pub fn title(mut self, member: &'static str) -> Resource {
        self.title = Some(member);
        self
    }

    /// Audit entries of this target kind link to the resource's detail.
    #[must_use]
    pub fn audit_target(mut self, kind: TargetKind) -> Resource {
        self.audit_target = Some(kind);
        self
    }

    /// The table of the index view; required.
    #[must_use]
    pub fn index(mut self, table: Table) -> Resource {
        self.index = Some(table);
        self
    }

    /// The create form.
    #[must_use]
    pub fn create(mut self, form: Form) -> Resource {
        self.create = Some(form);
        self
    }

    /// The detail view.
    #[must_use]
    pub fn detail(mut self, detail: Detail) -> Resource {
        self.detail = Some(detail);
        self
    }

    /// The name, without the namespace.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The label.
    #[must_use]
    pub fn label(&self) -> &Text {
        &self.label
    }

    /// A core resource with its fixed screens, paths and fault target.
    pub(crate) fn core(mut self, core: Core) -> Resource {
        self.nav = false;
        self.core = Some(core);
        self
    }

    /// The handle: `<namespace>.<name>`, or the name of a core resource.
    pub(crate) fn handle(&self, namespace: Option<&str>) -> String {
        namespace.map_or_else(
            || self.name.to_owned(),
            |namespace| format!("{namespace}.{}", self.name),
        )
    }

    /// The paths of the index, create and detail views, without `/admin`.
    pub(crate) fn paths(&self, namespace: Option<&str>) -> [Option<String>; 3] {
        if let Some(core) = &self.core {
            return core.paths.map(|path| path.map(str::to_owned));
        }
        let base = format!("/{}/{}", namespace.unwrap_or_default(), self.name);
        let create = self
            .create
            .as_ref()
            .filter(|form| form.layout == Layout::Page)
            .map(|_| format!("{base}/new"));
        let detail = self.detail.as_ref().map(|_| format!("{base}/{{id}}"));
        [Some(base), create, detail]
    }

    /// Every table: the index and the related tables of the detail.
    pub(crate) fn tables_mut(&mut self) -> impl Iterator<Item = &mut Table> {
        let related = self.detail.iter_mut().flat_map(|detail| {
            detail
                .tabs
                .iter_mut()
                .flat_map(|(_, _, sections)| sections.iter_mut())
                .chain(detail.sections.iter_mut())
                .filter_map(|section| match section {
                    Section::Related { table, .. } => Some(table),
                    _ => None,
                })
        });
        self.index.iter_mut().chain(related)
    }

    /// The screen names of the index, create and detail views.
    pub(crate) fn screens(&self) -> [Option<&'static str>; 3] {
        if let Some(core) = &self.core {
            return core.screens;
        }
        [
            Some("resource.index"),
            self.create
                .as_ref()
                .filter(|form| form.layout == Layout::Page)
                .map(|_| "resource.create"),
            self.detail.as_ref().map(|_| "resource.detail"),
        ]
    }

    /// The description as JSON.
    pub(crate) fn json(&self, namespace: Option<&str>, cx: &Cx<'_>) -> Value {
        let [index_path, create_path, detail_path] = self.paths(namespace);
        let [index_screen, create_screen, detail_screen] = self.screens();
        let scope = if self.core.as_ref().is_some_and(|core| core.site) {
            "site"
        } else {
            "install"
        };
        let fault = match &self.core {
            Some(core) => core.fault,
            None => Some("resource.load"),
        };
        let singular = self.singular.as_ref().unwrap_or(&self.label);
        json!({
            "handle": self.handle(namespace),
            "namespace": namespace,
            "scope": scope,
            "label": self.label.json(cx),
            "singular": singular.json(cx),
            "paths": { "index": index_path, "create": create_path, "detail": detail_path },
            "screens": { "index": index_screen, "create": create_screen, "detail": detail_screen },
            "needs": self.needs.iter().map(permission_wire).collect::<Vec<_>>(),
            "nav": self.nav,
            "record_key": self.record_key,
            "title": self.title,
            "audit_target": self.audit_target.as_ref().map(TargetKind::as_str),
            "fault": fault,
            "index": self.index.as_ref().map_or(Value::Null, |table| table.json(cx, self)),
            "create": self.create.as_ref().map_or(Value::Null, |form| form.json(cx, self)),
            "detail": self.detail.as_ref().map_or(Value::Null, |detail| detail.json(cx, self)),
        })
    }
}

// --- tables ---

/// The table of an index view or of a related section.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub(crate) read: &'static str,
    pub(crate) input: Vec<(&'static str, Ref)>,
    pub(crate) columns: Vec<Column>,
    pub(crate) search: Option<Text>,
    pub(crate) filters: Vec<Filter>,
    pub(crate) sort: Option<(Vec<&'static str>, &'static str)>,
    pub(crate) row_controls: Vec<Control>,
    pub(crate) header_controls: Vec<Control>,
    pub(crate) intro: Option<Text>,
    pub(crate) empty: Option<Text>,
    pub(crate) filtered_empty: Option<Text>,
    pub(crate) caption: Option<Text>,
}

impl Table {
    /// A table over a paged read.
    #[must_use]
    pub fn read(name: &'static str) -> Table {
        Table {
            read: name,
            input: Vec::new(),
            columns: Vec::new(),
            search: None,
            filters: Vec::new(),
            sort: None,
            row_controls: Vec::new(),
            header_controls: Vec::new(),
            intro: None,
            empty: None,
            filtered_empty: None,
            caption: None,
        }
    }

    /// A fixed member of the read's input.
    #[must_use]
    pub fn input(mut self, key: &'static str, value: Ref) -> Table {
        self.input.push((key, value));
        self
    }

    /// A column.
    #[must_use]
    pub fn column(mut self, column: Column) -> Table {
        self.columns.push(column);
        self
    }

    /// A search field, which sets the read's input `q`.
    #[must_use]
    pub fn search(mut self, label: impl Into<Text>) -> Table {
        self.search = Some(label.into());
        self
    }

    /// A filter.
    #[must_use]
    pub fn filter(mut self, filter: Filter) -> Table {
        self.filters.push(filter);
        self
    }

    /// The sort keys the read takes as `sort`, and the default one.
    #[must_use]
    pub fn sort(
        mut self,
        keys: impl IntoIterator<Item = &'static str>,
        default: &'static str,
    ) -> Table {
        self.sort = Some((keys.into_iter().collect(), default));
        self
    }

    /// A control on every row.
    #[must_use]
    pub fn row_control(mut self, control: Control) -> Table {
        self.row_controls.push(control);
        self
    }

    /// A control above the table.
    #[must_use]
    pub fn header_control(mut self, control: Control) -> Table {
        self.header_controls.push(control);
        self
    }

    /// A text above the table.
    #[must_use]
    pub fn intro(mut self, text: impl Into<Text>) -> Table {
        self.intro = Some(text.into());
        self
    }

    /// The text instead of the table when there is no row and no filter.
    #[must_use]
    pub fn empty(mut self, text: impl Into<Text>) -> Table {
        self.empty = Some(text.into());
        self
    }

    /// The text when no row matches the filters or the search.
    #[must_use]
    pub fn filtered_empty(mut self, text: impl Into<Text>) -> Table {
        self.filtered_empty = Some(text.into());
        self
    }

    /// The visually hidden caption; the resource's label by default.
    #[must_use]
    pub fn caption(mut self, text: impl Into<Text>) -> Table {
        self.caption = Some(text.into());
        self
    }

    pub(crate) fn json(&self, cx: &Cx<'_>, resource: &Resource) -> Value {
        let input: Map<String, Value> = self
            .input
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.json()))
            .collect();
        let caption = self.caption.as_ref().unwrap_or(&resource.label);
        json!({
            "read": self.read,
            "input": input,
            "search": self.search.as_ref().map(|label| json!({ "label": label.json(cx) })),
            "columns": self.columns.iter().map(|column| column.json(cx)).collect::<Vec<_>>(),
            "filters": self.filters.iter().map(|filter| filter.json(cx)).collect::<Vec<_>>(),
            "sort": self.sort.as_ref().map(|(keys, default)| json!({ "keys": keys, "default": default })),
            "row_controls": self.row_controls.iter().map(|control| control.json(cx, resource)).collect::<Vec<_>>(),
            "header_controls": self.header_controls.iter().map(|control| control.json(cx, resource)).collect::<Vec<_>>(),
            "intro": opt_text(self.intro.as_ref(), cx),
            "empty": opt_text(self.empty.as_ref(), cx),
            "filtered_empty": opt_text(self.filtered_empty.as_ref(), cx),
            "caption": caption.json(cx),
        })
    }
}

/// How a column renders its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColumnKind {
    Text,
    Template,
    Number,
    DateTime,
    Date,
    DaysUntil,
    Badge,
    Label,
    Actor,
    Target,
    Widget,
}

impl ColumnKind {
    fn wire(self) -> &'static str {
        match self {
            ColumnKind::Text => "text",
            ColumnKind::Template => "template",
            ColumnKind::Number => "number",
            ColumnKind::DateTime => "datetime",
            ColumnKind::Date => "date",
            ColumnKind::DaysUntil => "days_until",
            ColumnKind::Badge => "badge",
            ColumnKind::Label => "label",
            ColumnKind::Actor => "actor",
            ColumnKind::Target => "target",
            ColumnKind::Widget => "widget",
        }
    }
}

/// A column of a table, or a value of a `fields` section.
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub(crate) kind: ColumnKind,
    /// The member; for a template column, the template.
    pub(crate) member: &'static str,
    pub(crate) header: Text,
    pub(crate) sort: Option<&'static str>,
    pub(crate) link: bool,
    pub(crate) null_text: Option<Text>,
    pub(crate) fallback: Option<&'static str>,
    pub(crate) secondary: Option<(Secondary, Cond)>,
    pub(crate) tones: Vec<(&'static str, Tone, Text)>,
    pub(crate) badges: Vec<(Cond, Tone, Text)>,
    pub(crate) source: Option<LabelSource>,
    pub(crate) site_member: Option<&'static str>,
    pub(crate) widget: Option<Widget>,
    pub(crate) avatar: bool,
    pub(crate) dots: Vec<(&'static str, Dot)>,
}

impl Column {
    fn of(kind: ColumnKind, member: &'static str, header: Text) -> Column {
        Column {
            kind,
            member,
            header,
            sort: None,
            link: false,
            null_text: None,
            fallback: None,
            secondary: None,
            tones: Vec::new(),
            badges: Vec::new(),
            source: None,
            site_member: None,
            widget: None,
            avatar: false,
            dots: Vec::new(),
        }
    }

    /// The member's value as text.
    #[must_use]
    pub fn text(member: &'static str, header: impl Into<Text>) -> Column {
        Column::of(ColumnKind::Text, member, header.into())
    }

    /// A template with `{path}` placeholders: `"{leaf.title} ({leaf.path})"`.
    #[must_use]
    pub fn template(template: &'static str, header: impl Into<Text>) -> Column {
        Column::of(ColumnKind::Template, template, header.into())
    }

    /// A number in the user's language.
    #[must_use]
    pub fn number(member: &'static str, header: impl Into<Text>) -> Column {
        Column::of(ColumnKind::Number, member, header.into())
    }

    /// A date and time in the browser's time zone.
    #[must_use]
    pub fn datetime(member: &'static str, header: impl Into<Text>) -> Column {
        Column::of(ColumnKind::DateTime, member, header.into())
    }

    /// A date in the browser's time zone.
    #[must_use]
    pub fn date(member: &'static str, header: impl Into<Text>) -> Column {
        Column::of(ColumnKind::Date, member, header.into())
    }

    /// The whole days from now to the instant.
    #[must_use]
    pub fn days_until(member: &'static str, header: impl Into<Text>) -> Column {
        Column::of(ColumnKind::DaysUntil, member, header.into())
    }

    /// A badge whose text and tone come from the value (`tone`).
    #[must_use]
    pub fn badge(member: &'static str, header: impl Into<Text>) -> Column {
        Column::of(ColumnKind::Badge, member, header.into())
    }

    /// The label of the value from a source.
    #[must_use]
    pub fn label(member: &'static str, source: LabelSource, header: impl Into<Text>) -> Column {
        let mut column = Column::of(ColumnKind::Label, member, header.into());
        column.source = Some(source);
        column
    }

    /// An actor: a user, an agent token, the system or an extension.
    #[must_use]
    pub fn actor(member: &'static str, header: impl Into<Text>) -> Column {
        Column::of(ColumnKind::Actor, member, header.into())
    }

    /// An audit target, linked to its screen; `site_member` names the entry's site.
    #[must_use]
    pub fn target(
        member: &'static str,
        site_member: &'static str,
        header: impl Into<Text>,
    ) -> Column {
        let mut column = Column::of(ColumnKind::Target, member, header.into());
        column.site_member = Some(site_member);
        column
    }

    /// The read-only summary of a widget.
    #[must_use]
    pub fn widget(widget: Widget, member: &'static str, header: impl Into<Text>) -> Column {
        let mut column = Column::of(ColumnKind::Widget, member, header.into());
        column.widget = Some(widget);
        column
    }

    /// The header sorts the table by this sort key.
    #[must_use]
    pub fn sortable(mut self, sort_key: &'static str) -> Column {
        self.sort = Some(sort_key);
        self
    }

    /// The cell links to the record's detail.
    #[must_use]
    pub fn link_to_detail(mut self) -> Column {
        self.link = true;
        self
    }

    /// The text for a `null` or empty value.
    #[must_use]
    pub fn null_text(mut self, text: impl Into<Text>) -> Column {
        self.null_text = Some(text.into());
        self
    }

    /// The template used when a placeholder of a template column is `null`.
    #[must_use]
    pub fn fallback(mut self, template: &'static str) -> Column {
        self.fallback = Some(template);
        self
    }

    /// Muted text after the value, from a template, when `when` holds.
    #[must_use]
    pub fn secondary(mut self, template: &'static str, when: Cond) -> Column {
        self.secondary = Some((Secondary::Template(template), when));
        self
    }

    /// Muted text after the value, from a text with arguments, when `when` holds: a core
    /// description's translated secondary text.
    #[must_use]
    pub(crate) fn secondary_text(mut self, text: Text, when: Cond) -> Column {
        self.secondary = Some((Secondary::Text(text), when));
        self
    }

    /// The value is a person's name: the cell shows the initials in a round avatar before it, in
    /// the accent for the signed-in user (the row's `id`). For core descriptions.
    #[must_use]
    pub(crate) fn avatar(mut self) -> Column {
        self.avatar = true;
        self
    }

    /// A coloured dot before the label of these values. For core descriptions.
    #[must_use]
    pub(crate) fn dots(mut self, dots: &[(&'static str, Dot)]) -> Column {
        self.dots.extend_from_slice(dots);
        self
    }

    /// The badge of a badge column for one value.
    #[must_use]
    pub fn tone(mut self, value: &'static str, tone: Tone, text: impl Into<Text>) -> Column {
        self.tones.push((value, tone, text.into()));
        self
    }

    /// A badge after the value when `when` holds.
    #[must_use]
    pub fn with_badge(mut self, when: Cond, tone: Tone, text: impl Into<Text>) -> Column {
        self.badges.push((when, tone, text.into()));
        self
    }

    /// The members the column reads: its member, or every placeholder of its templates.
    pub(crate) fn members(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.kind == ColumnKind::Template {
            out.extend(placeholders(self.member));
            if let Some(fallback) = self.fallback {
                out.extend(placeholders(fallback));
            }
        } else {
            out.push(self.member);
        }
        if let Some(site) = self.site_member {
            out.push(site);
        }
        out
    }

    pub(crate) fn json(&self, cx: &Cx<'_>) -> Value {
        let tones: Map<String, Value> = self
            .tones
            .iter()
            .map(|(value, tone, text)| {
                (
                    (*value).to_owned(),
                    json!({ "tone": tone.wire(), "text": text.json(cx) }),
                )
            })
            .collect();
        let (member, template) = if self.kind == ColumnKind::Template {
            (None, Some(self.member))
        } else {
            (Some(self.member), None)
        };
        json!({
            "kind": self.kind.wire(),
            "member": member,
            "template": template,
            "header": self.header.json(cx),
            "sort": self.sort,
            "link": self.link.then_some("detail"),
            "null_text": opt_text(self.null_text.as_ref(), cx),
            "fallback": self.fallback,
            "secondary": self.secondary.as_ref().map(|(secondary, when)| match secondary {
                Secondary::Template(template) => json!({ "template": template, "text": null, "when": when.json() }),
                Secondary::Text(text) => json!({ "template": null, "text": text.json(cx), "when": when.json() }),
            }),
            "tones": tones,
            "badges": self.badges.iter().map(|(when, tone, text)| json!({ "when": when.json(), "tone": tone.wire(), "text": text.json(cx) })).collect::<Vec<_>>(),
            "source": self.source.as_ref().map(LabelSource::wire),
            "site_member": self.site_member,
            "widget": self.widget.map(Widget::wire),
            "avatar": self.avatar,
            "dots": self.dots.iter().map(|(value, dot)| ((*value).to_owned(), json!(dot.wire()))).collect::<Map<String, Value>>(),
        })
    }
}

/// The muted text after a column's value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Secondary {
    /// A template over the row's members.
    Template(&'static str),
    /// A text with arguments.
    Text(Text),
}

/// The `{path}` placeholders of a template.
pub(crate) fn placeholders(template: &'static str) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else { break };
        out.push(&after[..end]);
        rest = &after[end + 1..];
    }
    out
}

/// The colour of a dot before a label: in the status colours of admin-ux.md 2.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dot {
    /// Green, as Published.
    Positive,
    /// Purple, as Scheduled: waiting for something.
    Pending,
    /// Grey.
    Neutral,
}

impl Dot {
    fn wire(self) -> &'static str {
        match self {
            Dot::Positive => "positive",
            Dot::Pending => "pending",
            Dot::Neutral => "neutral",
        }
    }
}

/// The tone of a badge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Grey.
    Neutral,
    /// Green.
    Success,
    /// Amber.
    Warning,
    /// Red.
    Danger,
}

impl Tone {
    fn wire(self) -> &'static str {
        match self {
            Tone::Neutral => "neutral",
            Tone::Success => "success",
            Tone::Warning => "warning",
            Tone::Danger => "danger",
        }
    }
}

/// Where a label column gets the label of a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabelSource {
    /// A core enumeration family (`source`, `user_status`, …).
    Enum(&'static str),
    /// A content type's label; "Asset" for the value `asset`.
    ContentType,
    /// A site's name.
    Site,
    /// A site group's name.
    SiteGroup,
    /// A capability: a core one, or an extension's registered label.
    Capability,
    /// An audit code: a core one, or an extension's registered label.
    AuditCode,
    /// An audit target kind: a core one, or an extension's registered label.
    TargetKind,
}

impl LabelSource {
    fn wire(&self) -> String {
        match self {
            LabelSource::Enum(family) => format!("enum:{family}"),
            LabelSource::ContentType => "content_type".to_owned(),
            LabelSource::Site => "site".to_owned(),
            LabelSource::SiteGroup => "site_group".to_owned(),
            LabelSource::Capability => "capability".to_owned(),
            LabelSource::AuditCode => "audit_code".to_owned(),
            LabelSource::TargetKind => "target_kind".to_owned(),
        }
    }
}

/// One of the three named widgets of the admin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Widget {
    /// The scopes of an agent token: sites by leaf actions.
    ScopeMatrix,
    /// The role assignments of a user.
    RoleAssignments,
    /// One audit entry, in a slide-over.
    AuditEntry,
}

impl Widget {
    fn wire(self) -> &'static str {
        match self {
            Widget::ScopeMatrix => "scope_matrix",
            Widget::RoleAssignments => "role_assignments",
            Widget::AuditEntry => "audit_entry",
        }
    }
}

// --- filters ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FilterKind {
    Select,
    Radio,
    Combobox,
    DateFrom,
    DateTo,
}

/// A filter of a table; its key is an input of the table's read and a query parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub(crate) kind: FilterKind,
    pub(crate) key: &'static str,
    /// The read's input the key maps to, when a core URL names it otherwise (`group`).
    pub(crate) input: Option<&'static str>,
    pub(crate) label: Text,
    pub(crate) options: Option<Options>,
    /// The type a query value takes in the read's input: `boolean`, `integer` or `string`. The
    /// descriptions set it from the read's input schema when they are built.
    pub(crate) value: &'static str,
}

impl Filter {
    fn of(kind: FilterKind, key: &'static str, label: Text, options: Option<Options>) -> Filter {
        Filter {
            kind,
            key,
            input: None,
            label,
            options,
            value: "string",
        }
    }

    /// The read's input the query parameter maps to (a core URL that names it otherwise).
    pub(crate) fn maps_to(mut self, input: &'static str) -> Filter {
        self.input = Some(input);
        self
    }

    /// The read's input the filter sets.
    pub(crate) fn input_key(&self) -> &'static str {
        self.input.unwrap_or(self.key)
    }

    /// A select.
    #[must_use]
    pub fn select(key: &'static str, label: impl Into<Text>, options: Options) -> Filter {
        Filter::of(FilterKind::Select, key, label.into(), Some(options))
    }

    /// A radio group.
    #[must_use]
    pub fn radio(key: &'static str, label: impl Into<Text>, options: Options) -> Filter {
        Filter::of(FilterKind::Radio, key, label.into(), Some(options))
    }

    /// A combobox; with `Options::Read` typing queries the read.
    #[must_use]
    pub fn combobox(key: &'static str, label: impl Into<Text>, options: Options) -> Filter {
        Filter::of(FilterKind::Combobox, key, label.into(), Some(options))
    }

    /// The start of a time range: the start of the chosen day.
    #[must_use]
    pub fn date_from(key: &'static str, label: impl Into<Text>) -> Filter {
        Filter::of(FilterKind::DateFrom, key, label.into(), None)
    }

    /// The end of a time range: the start of the day after the chosen day.
    #[must_use]
    pub fn date_to(key: &'static str, label: impl Into<Text>) -> Filter {
        Filter::of(FilterKind::DateTo, key, label.into(), None)
    }

    fn json(&self, cx: &Cx<'_>) -> Value {
        let kind = match self.kind {
            FilterKind::Select => "select",
            FilterKind::Radio => "radio",
            FilterKind::Combobox => "combobox",
            FilterKind::DateFrom => "date_from",
            FilterKind::DateTo => "date_to",
        };
        json!({
            "kind": kind,
            "key": self.key,
            "input": self.input_key(),
            "type": self.value,
            "label": self.label.json(cx),
            "options": self.options.as_ref().map(|options| options.json(cx)),
        })
    }
}

/// Where the options of a filter or a select field come from.
#[derive(Clone, Debug, PartialEq)]
pub enum Options {
    /// Fixed values with their texts; the first is the "all" option when its value is `""`.
    Fixed(Vec<(&'static str, Text)>),
    /// A core enumeration family.
    Enum(&'static str),
    /// The sites the principal may access.
    Sites,
    /// The site groups.
    SiteGroups,
    /// The core audit codes, then the registered extension codes.
    AuditCodes,
    /// The items of a read: `value` and `label` name members of its items.
    Read {
        /// The read's name.
        name: &'static str,
        /// Fixed members of its input.
        input: Vec<(&'static str, Ref)>,
        /// The member of an item that is the option's value.
        value: &'static str,
        /// The member of an item that is the option's label.
        label: &'static str,
    },
}

impl Options {
    fn json(&self, cx: &Cx<'_>) -> Value {
        match self {
            Options::Fixed(items) => json!({
                "fixed": items.iter().map(|(value, text)| json!([value, text.json(cx)])).collect::<Vec<_>>(),
            }),
            Options::Enum(family) => json!({ "enum": family, "values": (cx.enums)(family) }),
            Options::Sites => json!({ "sites": true }),
            Options::SiteGroups => json!({ "site_groups": true }),
            Options::AuditCodes => json!({ "audit_codes": (cx.enums)("audit.action") }),
            Options::Read {
                name,
                input,
                value,
                label,
            } => {
                let input: Map<String, Value> = input
                    .iter()
                    .map(|(key, value)| ((*key).to_owned(), value.json()))
                    .collect();
                json!({ "read": { "name": name, "input": input, "value": value, "label": label } })
            }
        }
    }
}

// --- forms ---

/// Where a form renders.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Layout {
    Page,
    Dialog(Text),
    Inline,
}

/// A form whose values are the input of one action.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub(crate) update: bool,
    pub(crate) action: &'static str,
    pub(crate) version: Option<&'static str>,
    pub(crate) layout: Layout,
    pub(crate) fields: Vec<FormField>,
    pub(crate) submit: Option<Text>,
    pub(crate) success: Option<Success>,
    pub(crate) title: Option<Text>,
    pub(crate) errors: Vec<(&'static str, Text)>,
}

impl Form {
    fn of(update: bool, action: &'static str, layout: Layout) -> Form {
        Form {
            update,
            action,
            version: None,
            layout,
            fields: Vec::new(),
            submit: None,
            success: None,
            title: None,
            errors: Vec::new(),
        }
    }

    /// A form that creates a record with `action`; a page by default.
    #[must_use]
    pub fn create(action: &'static str) -> Form {
        Form::of(false, action, Layout::Page)
    }

    /// A form that changes the record with `action`; it sends the record key, and inline by
    /// default.
    #[must_use]
    pub fn update(action: &'static str) -> Form {
        Form::of(true, action, Layout::Inline)
    }

    /// The record member sent as `base_version`.
    #[must_use]
    pub fn version(mut self, member: &'static str) -> Form {
        self.version = Some(member);
        self
    }

    /// The form is a page of its own.
    #[must_use]
    pub fn page(mut self) -> Form {
        self.layout = Layout::Page;
        self
    }

    /// The form opens in a dialog with this title.
    #[must_use]
    pub fn dialog(mut self, title: impl Into<Text>) -> Form {
        self.layout = Layout::Dialog(title.into());
        self
    }

    /// The form sits inside a detail section.
    #[must_use]
    pub fn inline(mut self) -> Form {
        self.layout = Layout::Inline;
        self
    }

    /// A field.
    #[must_use]
    pub fn field(mut self, field: FormField) -> Form {
        self.fields.push(field);
        self
    }

    /// The submit button's label.
    #[must_use]
    pub fn submit(mut self, label: impl Into<Text>) -> Form {
        self.submit = Some(label.into());
        self
    }

    /// What happens after the action succeeded.
    #[must_use]
    pub fn success(mut self, success: Success) -> Form {
        self.success = Some(success);
        self
    }

    /// The heading of a form on a page of its own, instead of "Add {type}".
    #[must_use]
    pub(crate) fn titled(mut self, title: Text) -> Form {
        self.title = Some(title);
        self
    }

    /// The error text for an error kind, or `kind:reason` (`conflict:last_administrator`), that
    /// the form shows instead of the admin's own error toast.
    #[must_use]
    pub(crate) fn error(mut self, kind_and_reason: &'static str, text: Text) -> Form {
        self.errors.push((kind_and_reason, text));
        self
    }

    /// The toast of a successful submit: `toast.saved` for an update, else `toast.created`.
    fn default_toast(&self) -> Text {
        if self.update {
            Text::key("toast.saved")
        } else {
            Text::key("toast.created").singular("type")
        }
    }

    pub(crate) fn json(&self, cx: &Cx<'_>, resource: &Resource) -> Value {
        let (layout, title) = match &self.layout {
            Layout::Page => ("page", opt_text(self.title.as_ref(), cx)),
            Layout::Dialog(title) => ("dialog", title.json(cx)),
            Layout::Inline => ("inline", Value::Null),
        };
        let success = match self.success.clone() {
            // A toast an extension leaves out is the renderer's default.
            Some(success) if resource.core.is_none() => success.or_toast(self.default_toast()),
            Some(success) => success,
            None => Success {
                toast: Some(self.default_toast()),
                then: if !self.update && resource.detail.is_some() {
                    Then::ToDetail
                } else {
                    Then::Reload
                },
            },
        };
        let submit = self
            .submit
            .clone()
            .unwrap_or_else(|| Text::key("resource.submit"));
        let errors: Map<String, Value> = self
            .errors
            .iter()
            .map(|(kind, text)| ((*kind).to_owned(), text.json(cx)))
            .collect();
        json!({
            "kind": "form",
            "mode": if self.update { "update" } else { "create" },
            "layout": layout,
            "title": title,
            "action": self.action,
            "version": self.version,
            "fields": self.fields.iter().map(|field| field.json(cx)).collect::<Vec<_>>(),
            "submit": submit.json(cx),
            "success": success.json(cx),
            "errors": errors,
        })
    }
}

/// Limits of a form field: a text's length, a number's range, a list's count.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FieldLimits {
    max_length: Option<u32>,
    min: Option<f64>,
    max: Option<f64>,
    integer: bool,
    min_count: Option<u32>,
    max_count: Option<u32>,
}

impl FieldLimits {
    /// No limits.
    #[must_use]
    pub fn new() -> FieldLimits {
        FieldLimits::default()
    }

    /// The most characters of a text.
    #[must_use]
    pub fn max_length(mut self, max: u32) -> FieldLimits {
        self.max_length = Some(max);
        self
    }

    /// The smallest number.
    #[must_use]
    pub fn min(mut self, min: f64) -> FieldLimits {
        self.min = Some(min);
        self
    }

    /// The largest number.
    #[must_use]
    pub fn max(mut self, max: f64) -> FieldLimits {
        self.max = Some(max);
        self
    }

    /// Only whole numbers.
    #[must_use]
    pub fn integer(mut self) -> FieldLimits {
        self.integer = true;
        self
    }

    /// The fewest and most items of a list, a relation or a multi-select.
    #[must_use]
    pub fn count(mut self, min: Option<u32>, max: Option<u32>) -> FieldLimits {
        self.min_count = min;
        self.max_count = max;
        self
    }

    fn json(&self) -> Value {
        json!({
            "max_length": self.max_length,
            "min": self.min,
            "max": self.max,
            "integer": self.integer,
            "min_count": self.min_count,
            "max_count": self.max_count,
        })
    }
}

/// What a form field edits: a core field type, or a widget's editor.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FieldKind {
    Type(FieldType),
    Widget(Widget),
}

/// A field of a form; its value is the action's input member `input`.
#[derive(Clone, Debug, PartialEq)]
pub struct FormField {
    pub(crate) kind: FieldKind,
    pub(crate) input: &'static str,
    pub(crate) label: Text,
    pub(crate) required: bool,
    pub(crate) help: Option<Text>,
    pub(crate) default: Option<Value>,
    pub(crate) prefill: Option<&'static str>,
    pub(crate) options: Option<Options>,
    pub(crate) limits: Option<FieldLimits>,
    pub(crate) relation: Option<Vec<&'static str>>,
    pub(crate) link_types: Option<(Vec<LinkType>, bool)>,
    pub(crate) items: Vec<FormField>,
}

impl FormField {
    fn make(kind: FieldKind, input: &'static str, label: Text) -> FormField {
        FormField {
            kind,
            input,
            label,
            required: false,
            help: None,
            default: None,
            prefill: None,
            options: None,
            limits: None,
            relation: None,
            link_types: None,
            items: Vec::new(),
        }
    }

    /// A field of a core field type.
    #[must_use]
    pub fn of(field_type: FieldType, input: &'static str, label: impl Into<Text>) -> FormField {
        FormField::make(FieldKind::Type(field_type), input, label.into())
    }

    /// A widget's editor.
    #[must_use]
    pub fn widget(widget: Widget, input: &'static str, label: impl Into<Text>) -> FormField {
        FormField::make(FieldKind::Widget(widget), input, label.into())
    }

    /// The field needs a value.
    #[must_use]
    pub fn required(mut self) -> FormField {
        self.required = true;
        self
    }

    /// A help text below the field.
    #[must_use]
    pub fn help(mut self, text: impl Into<Text>) -> FormField {
        self.help = Some(text.into());
        self
    }

    /// The value of a new form.
    #[must_use]
    pub fn default(mut self, value: Value) -> FormField {
        self.default = Some(value);
        self
    }

    /// The record member an update form starts from; the input key by default.
    #[must_use]
    pub fn prefill(mut self, member: &'static str) -> FormField {
        self.prefill = Some(member);
        self
    }

    /// The options of a select or multi-select.
    #[must_use]
    pub fn options(mut self, options: Options) -> FormField {
        self.options = Some(options);
        self
    }

    /// Length, range and count limits.
    #[must_use]
    pub fn limits(mut self, limits: FieldLimits) -> FormField {
        self.limits = Some(limits);
        self
    }

    /// The content types a relation field may choose from.
    #[must_use]
    pub fn relation(mut self, content_types: &[&'static str]) -> FormField {
        self.relation = Some(content_types.to_vec());
        self
    }

    /// The link types of a link field; `url_accepts_path` lets its URL input take a path
    /// starting with `/`.
    #[must_use]
    pub fn link_types(mut self, types: &[LinkType], url_accepts_path: bool) -> FormField {
        self.link_types = Some((types.to_vec(), url_accepts_path));
        self
    }

    /// The fields of a struct, or of each row of a list.
    #[must_use]
    pub fn items(mut self, fields: impl IntoIterator<Item = FormField>) -> FormField {
        self.items.extend(fields);
        self
    }

    fn json(&self, cx: &Cx<'_>) -> Value {
        let (field_type, widget) = match &self.kind {
            FieldKind::Type(field_type) => (field_type.wire(), None),
            FieldKind::Widget(widget) => ("widget", Some(widget.wire())),
        };
        json!({
            "type": field_type,
            "widget": widget,
            "input": self.input,
            "label": self.label.json(cx),
            "required": self.required,
            "help": opt_text(self.help.as_ref(), cx),
            "default": self.default,
            "prefill": self.prefill.unwrap_or(self.input),
            "options": self.options.as_ref().map(|options| options.json(cx)),
            "limits": self.limits.as_ref().map(FieldLimits::json),
            "relation": self.relation,
            "link_types": self.link_types.as_ref().map(|(types, _)| types.iter().map(|t| t.wire()).collect::<Vec<_>>()),
            "url_accepts_path": self.link_types.as_ref().is_some_and(|(_, path)| *path),
            "items": self.items.iter().map(|field| field.json(cx)).collect::<Vec<_>>(),
        })
    }
}

// --- details ---

/// The detail view of one record.
#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    pub(crate) read: &'static str,
    pub(crate) key_input: &'static str,
    pub(crate) header_controls: Vec<Control>,
    pub(crate) badges: Vec<(&'static str, Tones)>,
    pub(crate) tabs: Vec<(&'static str, Text, Vec<Section>)>,
    pub(crate) sections: Vec<Section>,
}

impl Detail {
    /// A detail over a read whose input `key_input` takes the record key.
    #[must_use]
    pub fn read(name: &'static str, key_input: &'static str) -> Detail {
        Detail {
            read: name,
            key_input,
            header_controls: Vec::new(),
            badges: Vec::new(),
            tabs: Vec::new(),
            sections: Vec::new(),
        }
    }

    /// A control beside the heading.
    #[must_use]
    pub fn header_control(mut self, control: Control) -> Detail {
        self.header_controls.push(control);
        self
    }

    /// A badge after the heading, from a member's value.
    #[must_use]
    pub fn badge(mut self, member: &'static str, tones: Tones) -> Detail {
        self.badges.push((member, tones));
        self
    }

    /// A tab with its sections.
    #[must_use]
    pub fn tab(
        mut self,
        handle: &'static str,
        label: impl Into<Text>,
        sections: Vec<Section>,
    ) -> Detail {
        self.tabs.push((handle, label.into(), sections));
        self
    }

    /// A section, without tabs.
    #[must_use]
    pub fn section(mut self, section: Section) -> Detail {
        self.sections.push(section);
        self
    }

    /// Every section, of the tabs and without.
    pub(crate) fn all_sections(&self) -> impl Iterator<Item = &Section> {
        self.tabs
            .iter()
            .flat_map(|(_, _, sections)| sections.iter())
            .chain(self.sections.iter())
    }

    pub(crate) fn json(&self, cx: &Cx<'_>, resource: &Resource) -> Value {
        let badge = |(member, tones): &(&'static str, Tones)| {
            let tones: Map<String, Value> = tones
                .iter()
                .map(|(value, tone, text)| {
                    (
                        (*value).to_owned(),
                        json!({ "tone": tone.wire(), "text": text.json(cx) }),
                    )
                })
                .collect();
            json!({ "member": member, "tones": tones })
        };
        json!({
            "read": self.read,
            "key_input": self.key_input,
            "header_controls": self.header_controls.iter().map(|control| control.json(cx, resource)).collect::<Vec<_>>(),
            "badges": self.badges.iter().map(badge).collect::<Vec<_>>(),
            "tabs": self.tabs.iter().map(|(handle, label, sections)| json!({
                "handle": handle,
                "label": label.json(cx),
                "sections": sections.iter().map(|section| section.json(cx, resource)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "sections": self.sections.iter().map(|section| section.json(cx, resource)).collect::<Vec<_>>(),
        })
    }
}

/// A section of a detail.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "the variants are the description's own; a description is built once at boot"
)]
pub enum Section {
    /// The columns' headers and the record's rendered values.
    Fields {
        /// An optional heading.
        heading: Option<Text>,
        /// The values.
        columns: Vec<Column>,
    },
    /// One row per declared value: its label, and `yes` when the record's array holds it.
    Checklist {
        /// The table's caption.
        heading: Text,
        /// The record's array member.
        member: &'static str,
        /// The declared values with their labels.
        rows: Vec<(&'static str, Text)>,
        /// The text of a held value.
        yes: Text,
        /// The text of a value that is not held.
        no: Text,
    },
    /// The labels of the record's array member.
    List {
        /// The list's heading.
        heading: Text,
        /// The record's array member.
        member: &'static str,
        /// Where the labels come from.
        source: LabelSource,
    },
    /// A table of the record's array member.
    Table {
        /// The table's caption.
        heading: Text,
        /// The record's array member.
        member: &'static str,
        /// The columns.
        columns: Vec<Column>,
    },
    /// A table over another read whose input refers to the record; `data.related.<name>`.
    Related {
        /// The name of its data.
        name: &'static str,
        /// An optional heading.
        heading: Option<Text>,
        /// The table.
        table: Table,
    },
    /// An inline form.
    Form(Form),
}

impl Section {
    fn json(&self, cx: &Cx<'_>, resource: &Resource) -> Value {
        match self {
            Section::Fields { heading, columns } => json!({
                "kind": "fields",
                "heading": opt_text(heading.as_ref(), cx),
                "columns": columns.iter().map(|column| column.json(cx)).collect::<Vec<_>>(),
            }),
            Section::Checklist {
                heading,
                member,
                rows,
                yes,
                no,
            } => json!({
                "kind": "checklist",
                "heading": heading.json(cx),
                "member": member,
                "rows": rows.iter().map(|(value, text)| json!([value, text.json(cx)])).collect::<Vec<_>>(),
                "yes": yes.json(cx),
                "no": no.json(cx),
            }),
            Section::List {
                heading,
                member,
                source,
            } => json!({
                "kind": "list",
                "heading": heading.json(cx),
                "member": member,
                "source": source.wire(),
            }),
            Section::Table {
                heading,
                member,
                columns,
            } => json!({
                "kind": "table",
                "heading": heading.json(cx),
                "member": member,
                "columns": columns.iter().map(|column| column.json(cx)).collect::<Vec<_>>(),
            }),
            Section::Related {
                name,
                heading,
                table,
            } => json!({
                "kind": "related",
                "name": name,
                "heading": opt_text(heading.as_ref(), cx),
                "table": table.json(cx, resource),
            }),
            Section::Form(form) => json!({ "kind": "form", "form": form.json(cx, resource) }),
        }
    }
}

// --- controls ---

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ControlKind {
    Dispatch(&'static str),
    Create,
    Link(LinkTarget),
    Panel(Widget),
}

/// Something the user activates: it dispatches an action, opens the create form, follows a link
/// or opens a widget in a slide-over.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub(crate) kind: ControlKind,
    pub(crate) label: Option<Text>,
    pub(crate) input: Vec<(&'static str, Ref)>,
    pub(crate) form: Option<Form>,
    pub(crate) confirm: Option<Confirm>,
    pub(crate) result: Option<ShowOnce>,
    pub(crate) success: Option<Success>,
    pub(crate) errors: Vec<(&'static str, Text)>,
    pub(crate) visible_when: Option<Cond>,
    pub(crate) disabled_when: Option<(Cond, Text)>,
    pub(crate) needs: Option<Vec<Permission>>,
    pub(crate) by: Option<(&'static str, Vec<(&'static str, &'static str)>)>,
}

impl Control {
    fn of(kind: ControlKind, label: Option<Text>) -> Control {
        Control {
            kind,
            label,
            input: Vec::new(),
            form: None,
            confirm: None,
            result: None,
            success: None,
            errors: Vec::new(),
            visible_when: None,
            disabled_when: None,
            needs: None,
            by: None,
        }
    }

    /// Dispatches `action`.
    #[must_use]
    pub fn dispatch(action: &'static str, label: impl Into<Text>) -> Control {
        Control::of(ControlKind::Dispatch(action), Some(label.into()))
    }

    /// Opens the resource's create form.
    #[must_use]
    pub fn create() -> Control {
        Control::of(ControlKind::Create, None)
    }

    /// Follows a link to another resource or a leaf.
    #[must_use]
    pub fn link(label: impl Into<Text>, to: LinkTarget) -> Control {
        Control::of(ControlKind::Link(to), Some(label.into()))
    }

    /// Opens a widget in a slide-over.
    #[must_use]
    pub fn panel(widget: Widget, label: impl Into<Text>) -> Control {
        Control::of(ControlKind::Panel(widget), Some(label.into()))
    }

    /// The label of a control that has a default one (`create`).
    #[must_use]
    pub fn label(mut self, label: impl Into<Text>) -> Control {
        self.label = Some(label.into());
        self
    }

    /// A member of the action's input.
    #[must_use]
    pub fn input(mut self, key: &'static str, value: Ref) -> Control {
        self.input.push((key, value));
        self
    }

    /// A form dialog before the dispatch; its values join the input.
    #[must_use]
    pub fn form(mut self, form: Form) -> Control {
        self.form = Some(form);
        self
    }

    /// A confirmation before the dispatch.
    #[must_use]
    pub fn confirm(mut self, confirm: Confirm) -> Control {
        self.confirm = Some(confirm);
        self
    }

    /// A value of the output shown once after the dispatch.
    #[must_use]
    pub fn result(mut self, result: ShowOnce) -> Control {
        self.result = Some(result);
        self
    }

    /// What happens after the action succeeded.
    #[must_use]
    pub fn success(mut self, success: Success) -> Control {
        self.success = Some(success);
        self
    }

    /// The error toast for an error kind, or `kind:reason` (`conflict:slug_taken`).
    #[must_use]
    pub fn error(mut self, kind_and_reason: &'static str, text: impl Into<Text>) -> Control {
        self.errors.push((kind_and_reason, text.into()));
        self
    }

    /// Shown only while the condition holds.
    #[must_use]
    pub fn visible_when(mut self, cond: Cond) -> Control {
        self.visible_when = Some(cond);
        self
    }

    /// Disabled, with the reason as its description, while the condition holds.
    #[must_use]
    pub fn disabled_when(mut self, cond: Cond, reason: impl Into<Text>) -> Control {
        self.disabled_when = Some((cond, reason.into()));
        self
    }

    /// Narrows the action's own needs: the control shows only for these.
    #[must_use]
    pub fn needs(mut self, any_of: impl IntoIterator<Item = Permission>) -> Control {
        self.needs = Some(any_of.into_iter().collect());
        self
    }

    /// The action is chosen by a row member's value.
    #[must_use]
    pub fn by(
        mut self,
        member: &'static str,
        actions: Vec<(&'static str, &'static str)>,
    ) -> Control {
        self.by = Some((member, actions));
        self
    }

    /// The actions the control dispatches.
    pub(crate) fn actions(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if let ControlKind::Dispatch(action) = &self.kind {
            out.push(*action);
        }
        if let Some((_, actions)) = &self.by {
            out.extend(actions.iter().map(|(_, action)| *action));
        }
        out
    }

    pub(crate) fn json(&self, cx: &Cx<'_>, resource: &Resource) -> Value {
        let (kind, action, to, widget) = match &self.kind {
            ControlKind::Dispatch(action) => ("dispatch", Some(*action), Value::Null, None),
            ControlKind::Create => ("create", None, Value::Null, None),
            ControlKind::Link(target) => ("link", None, target.json(), None),
            ControlKind::Panel(widget) => ("panel", None, Value::Null, Some(widget.wire())),
        };
        let mut needs: Vec<String> = Vec::new();
        let mut user_only = false;
        let mut destructive = true;
        let mut facts_of = |action: &str| {
            if let Some(facts) = (cx.action)(action) {
                for need in facts.needs {
                    if !needs.contains(&need) {
                        needs.push(need);
                    }
                }
                user_only |= facts.user_only;
                destructive &= facts.destructive;
            } else {
                destructive = false;
            }
        };
        match &self.kind {
            ControlKind::Create => {
                if let Some(form) = &resource.create {
                    facts_of(form.action);
                }
            }
            _ => {
                for action in self.actions() {
                    facts_of(action);
                }
            }
        }
        if let Some(own) = &self.needs {
            needs = own.iter().map(permission_wire).collect();
        }
        let label = self.label.clone().unwrap_or_else(|| match &self.kind {
            ControlKind::Create => Text::key("list.add").singular("type"),
            _ => Text::key("resource.submit"),
        });
        let input: Map<String, Value> = self
            .input
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.json()))
            .collect();
        let errors: Map<String, Value> = self
            .errors
            .iter()
            .map(|(kind, text)| ((*kind).to_owned(), text.json(cx)))
            .collect();
        let mut success = self
            .success
            .clone()
            .unwrap_or_else(|| Success::new().then(Then::Reload));
        // A toast an extension's dispatch leaves out is the renderer's default: its form's, or
        // a delete toast only when every possible action is destructive.
        if resource.core.is_none() && matches!(self.kind, ControlKind::Dispatch(_)) {
            let default = match (&self.form, success.then) {
                (Some(form), _) => Some(form.default_toast()),
                (None, Then::RemoveRow | Then::ToIndex) if destructive => {
                    Some(Text::key("toast.deleted").singular("type"))
                }
                (None, _) => None,
            };
            if let Some(default) = default {
                success = success.or_toast(default);
            }
        }
        json!({
            "kind": kind,
            "action": action,
            "by": self.by.as_ref().map(|(member, actions)| {
                let map: Map<String, Value> = actions.iter().map(|(value, action)| ((*value).to_owned(), json!(action))).collect();
                json!({ "member": member, "actions": map })
            }),
            "label": label.json(cx),
            "needs": needs,
            "user_only": user_only,
            "input": input,
            "form": self.form.as_ref().map(|form| form.json(cx, resource)),
            "confirm": self.confirm.as_ref().map(|confirm| confirm.json(cx, &label)),
            "result": self.result.as_ref().map(|result| result.json(cx)),
            "success": success.json(cx),
            "errors": errors,
            "visible_when": self.visible_when.as_ref().map(Cond::json),
            "disabled_when": self.disabled_when.as_ref().map(|(cond, reason)| json!({ "when": cond.json(), "reason": reason.json(cx) })),
            "to": to,
            "widget": widget,
        })
    }
}

/// Where a link control goes.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkTarget {
    /// Another resource's index, by handle.
    Resource(&'static str),
    /// Another resource's index with filter query parameters.
    ResourceFiltered(&'static str, Vec<(&'static str, Ref)>),
    /// A leaf's edit screen: the leaf and the site.
    Leaf(Ref, Ref),
}

impl LinkTarget {
    fn json(&self) -> Value {
        match self {
            LinkTarget::Resource(handle) => json!({ "resource": handle, "query": {} }),
            LinkTarget::ResourceFiltered(handle, query) => {
                let query: Map<String, Value> = query
                    .iter()
                    .map(|(key, value)| ((*key).to_owned(), value.json()))
                    .collect();
                json!({ "resource": handle, "query": query })
            }
            LinkTarget::Leaf(leaf, site) => json!({ "leaf": leaf.json(), "site": site.json() }),
        }
    }
}

/// A confirmation dialog before a dispatch.
#[derive(Clone, Debug, PartialEq)]
pub struct Confirm {
    pub(crate) title: Text,
    pub(crate) text: Option<Text>,
    pub(crate) confirm: Option<Text>,
    pub(crate) danger: bool,
}

impl Confirm {
    /// A confirmation titled `title`; its confirm button has the control's label.
    #[must_use]
    pub fn new(title: impl Into<Text>) -> Confirm {
        Confirm {
            title: title.into(),
            text: None,
            confirm: None,
            danger: false,
        }
    }

    /// The text below the title.
    #[must_use]
    pub fn text(mut self, text: impl Into<Text>) -> Confirm {
        self.text = Some(text.into());
        self
    }

    /// The confirm button's label.
    #[must_use]
    pub fn confirm_label(mut self, label: impl Into<Text>) -> Confirm {
        self.confirm = Some(label.into());
        self
    }

    /// The confirm button has the danger style, and focus starts on "Cancel".
    #[must_use]
    pub fn danger(mut self) -> Confirm {
        self.danger = true;
        self
    }

    fn json(&self, cx: &Cx<'_>, label: &Text) -> Value {
        json!({
            "danger": self.danger,
            "title": self.title.json(cx),
            "text": opt_text(self.text.as_ref(), cx),
            "confirm": self.confirm.as_ref().unwrap_or(label).json(cx),
        })
    }
}

/// A value of the action's output shown once, in the dialog, and never stored.
#[derive(Clone, Debug, PartialEq)]
pub struct ShowOnce {
    pub(crate) text: Option<Text>,
    pub(crate) member: &'static str,
    pub(crate) label: Text,
    pub(crate) copy: Option<Text>,
    pub(crate) copied: Option<Text>,
    pub(crate) done: Option<Text>,
}

impl ShowOnce {
    /// Shows the output member `member` in a read-only field labelled `label`.
    #[must_use]
    pub fn new(member: &'static str, label: impl Into<Text>) -> ShowOnce {
        ShowOnce {
            text: None,
            member,
            label: label.into(),
            copy: None,
            copied: None,
            done: None,
        }
    }

    /// The text above the field.
    #[must_use]
    pub fn text(mut self, text: impl Into<Text>) -> ShowOnce {
        self.text = Some(text.into());
        self
    }

    /// The copy button's label.
    #[must_use]
    pub fn copy(mut self, label: impl Into<Text>) -> ShowOnce {
        self.copy = Some(label.into());
        self
    }

    /// The toast after copying.
    #[must_use]
    pub fn copied(mut self, toast: impl Into<Text>) -> ShowOnce {
        self.copied = Some(toast.into());
        self
    }

    /// The label of the button that closes the dialog.
    #[must_use]
    pub fn done(mut self, label: impl Into<Text>) -> ShowOnce {
        self.done = Some(label.into());
        self
    }

    fn json(&self, cx: &Cx<'_>) -> Value {
        json!({
            "text": opt_text(self.text.as_ref(), cx),
            "member": self.member,
            "label": self.label.json(cx),
            "copy": self.copy.clone().unwrap_or_else(|| Text::key("resource.copy")).json(cx),
            "copied": opt_text(self.copied.as_ref(), cx),
            "done": self.done.clone().unwrap_or_else(|| Text::key("resource.done")).json(cx),
        })
    }
}

/// What follows a successful action: a toast, then a reload or a navigation.
#[derive(Clone, Debug, PartialEq)]
pub struct Success {
    pub(crate) toast: Option<Text>,
    pub(crate) then: Then,
}

impl Success {
    /// No toast; reloads the screen.
    #[must_use]
    pub fn new() -> Success {
        Success {
            toast: None,
            then: Then::Reload,
        }
    }

    /// A success toast; reloads the screen.
    #[must_use]
    pub fn toast(text: impl Into<Text>) -> Success {
        Success {
            toast: Some(text.into()),
            then: Then::Reload,
        }
    }

    /// What follows the toast.
    #[must_use]
    pub fn then(mut self, then: Then) -> Success {
        self.then = then;
        self
    }

    /// This success with `toast` when it has none.
    fn or_toast(mut self, toast: Text) -> Success {
        if self.toast.is_none() {
            self.toast = Some(toast);
        }
        self
    }

    fn json(&self, cx: &Cx<'_>) -> Value {
        let then = match self.then {
            Then::Reload => "reload",
            Then::RemoveRow => "remove_row",
            Then::ToIndex => "to_index",
            Then::ToDetail => "to_detail",
        };
        json!({ "toast": opt_text(self.toast.as_ref(), cx), "then": then })
    }
}

impl Default for Success {
    fn default() -> Success {
        Success::new()
    }
}

/// What follows a successful action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// Reloads the current screen's props.
    Reload,
    /// Removes the row (row controls).
    RemoveRow,
    /// Goes to the resource's index.
    ToIndex,
    /// Goes to the new record's detail.
    ToDetail,
}

// --- leaf slots ---

/// Where a leaf slot appears on the edit screen of a leaf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotKind {
    /// A tab after the content type's own tabs.
    Tab,
    /// A card at the end of the aside.
    Card,
}

/// A tab or card on the edit screen of a leaf that shows one of the extension's resources for that
/// leaf.
#[derive(Clone, Debug, PartialEq)]
pub struct LeafSlot {
    name: &'static str,
    kind: SlotKind,
    label: Text,
    content_types: Vec<&'static str>,
    resource: Option<&'static str>,
    leaf_input: &'static str,
    site_input: Option<&'static str>,
    limit: Option<u8>,
}

/// The rows a card shows when the slot sets no limit.
const CARD_ROWS: u8 = 5;

impl LeafSlot {
    fn new(name: &'static str, kind: SlotKind, label: Text) -> LeafSlot {
        LeafSlot {
            name,
            kind,
            label,
            content_types: Vec::new(),
            resource: None,
            leaf_input: "leaf",
            site_input: None,
            limit: None,
        }
    }

    /// A tab named `name` (lowercase kebab-case), labelled `label`.
    #[must_use]
    pub fn tab(name: &'static str, label: impl Into<Text>) -> LeafSlot {
        LeafSlot::new(name, SlotKind::Tab, label.into())
    }

    /// A card named `name` (lowercase kebab-case), labelled `label`.
    #[must_use]
    pub fn card(name: &'static str, label: impl Into<Text>) -> LeafSlot {
        LeafSlot::new(name, SlotKind::Card, label.into())
    }

    /// The content types on whose edit screens the slot shows: at least one.
    #[must_use]
    pub fn content_types(mut self, handles: &[&'static str]) -> LeafSlot {
        self.content_types = handles.to_vec();
        self
    }

    /// The resource the slot shows: one of the same extension, by its name.
    #[must_use]
    pub fn resource(mut self, name: &'static str) -> LeafSlot {
        self.resource = Some(name);
        self
    }

    /// The input of the resource's index read that takes the leaf. Default `leaf`.
    #[must_use]
    pub fn leaf_input(mut self, key: &'static str) -> LeafSlot {
        self.leaf_input = key;
        self
    }

    /// The input of the resource's index read that takes the site of the edit screen.
    #[must_use]
    pub fn site_input(mut self, key: &'static str) -> LeafSlot {
        self.site_input = Some(key);
        self
    }

    /// The rows a card shows, 1 to 20. Default 5; a tab shows its table's pages.
    #[must_use]
    pub fn limit(mut self, rows: u8) -> LeafSlot {
        self.limit = Some(rows);
        self
    }

    /// The name, without the namespace.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// A tab or a card.
    #[must_use]
    pub fn kind(&self) -> SlotKind {
        self.kind
    }

    /// The label.
    #[must_use]
    pub fn label(&self) -> &Text {
        &self.label
    }

    /// The content types it shows on.
    pub(crate) fn content_type_handles(&self) -> &[&'static str] {
        &self.content_types
    }

    /// The name of the resource it shows, when one is set.
    pub(crate) fn resource_name(&self) -> Option<&'static str> {
        self.resource
    }

    /// The leaf input, the site input and, for a card, `per_page`: the inputs its read takes.
    pub(crate) fn read_inputs(&self) -> Vec<&'static str> {
        let mut inputs = vec![self.leaf_input];
        inputs.extend(self.site_input);
        if self.kind == SlotKind::Card {
            inputs.push("per_page");
        }
        inputs
    }

    /// The rows of a card: its limit, else the default; `None` for a tab.
    pub(crate) fn rows(&self) -> Option<u8> {
        match self.kind {
            SlotKind::Tab => None,
            SlotKind::Card => Some(self.limit.unwrap_or(CARD_ROWS)),
        }
    }

    /// The limit as set, for the boot check of its range.
    pub(crate) fn set_limit(&self) -> Option<u8> {
        self.limit
    }

    /// The handle: `<namespace>.<name>`.
    pub(crate) fn handle(&self, namespace: &str) -> String {
        format!("{namespace}.{}", self.name)
    }

    /// The JSON form of `resource_describe`'s `slots`.
    pub(crate) fn json(&self, namespace: &str, cx: &Cx<'_>) -> Value {
        json!({
            "handle": self.handle(namespace),
            "kind": match self.kind { SlotKind::Tab => "tab", SlotKind::Card => "card" },
            "label": self.label.json(cx),
            "content_types": self.content_types,
            "resource": self.resource.map(|name| format!("{namespace}.{name}")),
            "leaf_input": self.leaf_input,
            "site_input": self.site_input,
            "limit": self.rows(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_the_row_is_not_enough_to_claim_a_deletion() {
        let resource = Resource::new("variants", ("Variants", "Varianten"));
        let cx = Cx {
            language: Some("en"),
            action: &|name| {
                Some(ActionFacts {
                    needs: Vec::new(),
                    user_only: false,
                    destructive: name == "delete",
                })
            },
            enums: &|_| Vec::new(),
        };
        for then in [Then::RemoveRow, Then::ToIndex] {
            let toast = |action| {
                Control::dispatch(action, ("Run", "Uitvoeren"))
                    .success(Success::new().then(then))
                    .json(&cx, &resource)["success"]["toast"]
                    .clone()
            };
            assert!(toast("restore").is_null());
            assert_eq!(toast("delete")["key"], "toast.deleted");
        }
    }

    #[test]
    fn templates_name_their_placeholders() {
        assert_eq!(
            placeholders("{leaf.title} ({leaf.path})"),
            vec!["leaf.title", "leaf.path"]
        );
        assert_eq!(placeholders("{to.url}"), vec!["to.url"]);
        assert!(placeholders("plain").is_empty());
    }

    #[test]
    fn a_text_resolves_to_the_language_or_stays_canonical() {
        let none = |_: &str| None;
        let no_enums = |_: &str| Vec::new();
        let text = Text::from(("Variants", "Varianten"));
        let en = Cx {
            language: Some("en"),
            action: &none,
            enums: &no_enums,
        };
        let nl = Cx {
            language: Some("nl"),
            action: &none,
            enums: &no_enums,
        };
        let canonical = Cx {
            language: None,
            action: &none,
            enums: &no_enums,
        };
        assert_eq!(text.json(&en), json!({ "text": "Variants" }));
        assert_eq!(text.json(&nl), json!({ "text": "Varianten" }));
        assert_eq!(
            text.json(&canonical),
            json!({ "text": { "en": "Variants", "nl": "Varianten" } })
        );
        let english_only = Text::from(Label::new("Name"));
        assert_eq!(english_only.json(&nl), json!({ "text": "Name" }));
        assert_eq!(
            Text::key("list.add").singular("type").json(&nl),
            json!({ "key": "list.add", "args": { "type": { "singular": true } } })
        );
    }
}
