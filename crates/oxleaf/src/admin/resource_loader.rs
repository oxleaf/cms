//! The one loader of every resource screen: the core screens of users, roles, agent tokens, the
//! audit log, redirects and the trash, and the generic `resource.index`, `resource.create` and
//! `resource.detail` of the extensions. It runs as the principal, has no side effects, and the
//! first error of a read is the screen's error.

use serde_json::{Map, Value, json};

use super::describe::{self, Described, Descriptions};
use super::loaders::{LoadCx, Loaded, Request, denied, not_found, view};
use super::resource::{
    ControlKind, FieldKind, Filter, FilterKind, Form, Layout, Options, Ref, Section, Table, Widget,
};
use super::resources::TRASH_TOTAL;
use crate::action::{Error, ErrorKind, Permission};
use crate::auth::Capability;

/// Which view of a resource a screen shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewKind {
    Index,
    Create,
    Detail,
}

/// Loads a resource screen.
pub(crate) async fn load(cx: &LoadCx, request: &Request<'_>) -> Result<Loaded, Error> {
    let descriptions = laravel::resolve::<Descriptions>()
        .await
        .map_err(|_| Error::internal())?;
    let (described, kind) = resolve_screen(&descriptions, request)?;
    let resource = &described.resource;
    let summary = cx.summary().await;
    if !describe::may_see(resource, summary) {
        return Err(denied(
            format!("You may not see {}.", described.handle()),
            None,
        ));
    }
    let site = request.params.get("site").map(String::as_str);
    let site_scoped = resource.core.as_ref().is_some_and(|core| core.site);
    if site_scoped
        && let Some(site) = site
        && !resource
            .needs
            .iter()
            .any(|need| describe::holds(need, summary, Some(site)))
    {
        return Err(denied(
            format!("You may not see {} on {site}.", described.handle()),
            Some(site),
        ));
    }
    let record_id = record_param(request);
    let scope = Scope {
        cx,
        request,
        record_id: record_id.as_deref(),
        site: if site_scoped { site } else { None },
    };
    let mut data = Map::new();
    let view_name = match kind {
        ViewKind::Index => {
            let Some(table) = &resource.index else {
                return Err(not_found("resource", &described.handle()));
            };
            if scope.wants("rows") {
                data.insert("rows".into(), index_rows(&scope, table).await?);
            }
            // "Empty trash" states and is disabled by the whole trash, which it removes whatever the
            // filters show (admin-resources.md 14); only its holders see the button.
            if described.namespace.is_none()
                && resource.name == "trash"
                && scope.wants(TRASH_TOTAL)
                && describe::holds(
                    &Permission::Capability(Capability::TrashEmpty),
                    summary,
                    None,
                )
            {
                let exec = cx.runtime.reader.exec();
                let total = crate::editorial::trash::store::count_on(&exec).await?;
                data.insert(TRASH_TOTAL.into(), json!(total));
            }
            if scope.wants("options") {
                let mut forms: Vec<&Form> = control_forms(table);
                if let Some(create) = resource
                    .create
                    .as_ref()
                    .filter(|form| matches!(form.layout, Layout::Dialog(_)))
                {
                    forms.push(create);
                }
                let mut loaded = options(&scope, &table.filters, &forms, None).await?;
                let summary_roles = table
                    .columns
                    .iter()
                    .any(|column| column.widget == Some(Widget::RoleAssignments));
                if summary_roles && loaded.get("roles").is_none() {
                    loaded["roles"] = run_read(cx, "role_list", json!({})).await?;
                }
                data.insert("options".into(), loaded);
            }
            "resource.index"
        }
        ViewKind::Create => {
            let Some(form) = resource
                .create
                .as_ref()
                .filter(|form| form.layout == Layout::Page)
            else {
                return Err(not_found("resource", &described.handle()));
            };
            if scope.wants("options") {
                data.insert("options".into(), options(&scope, &[], &[form], None).await?);
            }
            "resource.form"
        }
        ViewKind::Detail => {
            let Some(detail) = &resource.detail else {
                return Err(not_found("resource", &described.handle()));
            };
            let id = scope.record_id.unwrap_or_default();
            let record = run_read(cx, detail.read, json!({ detail.key_input: id }))
                .await
                .map_err(|error| {
                    if error.kind == ErrorKind::InvalidInput {
                        not_found("record", id)
                    } else {
                        error
                    }
                })?;
            let tab = request
                .query("tab")
                .filter(|tab| detail.tabs.iter().any(|(handle, _, _)| handle == tab))
                .or_else(|| detail.tabs.first().map(|(handle, _, _)| *handle));
            let sections: Vec<&Section> = match tab {
                Some(tab) => detail
                    .tabs
                    .iter()
                    .filter(|(handle, _, _)| *handle == tab)
                    .flat_map(|(_, _, sections)| sections.iter())
                    .chain(detail.sections.iter())
                    .collect(),
                None => detail.sections.iter().collect(),
            };
            if scope.wants("related") {
                let mut related = Map::new();
                for section in &sections {
                    if let Section::Related { name, table, .. } = section {
                        let input = table_input(&scope, table, Some(&record));
                        related.insert((*name).to_owned(), run_read(cx, table.read, input).await?);
                    }
                }
                data.insert("related".into(), Value::Object(related));
            }
            if scope.wants("options") {
                let mut forms: Vec<&Form> = detail
                    .header_controls
                    .iter()
                    .filter_map(|control| control.form.as_ref())
                    .collect();
                for section in detail.all_sections() {
                    match section {
                        Section::Form(form) => forms.push(form),
                        Section::Related { table, .. } => forms.extend(control_forms(table)),
                        _ => {}
                    }
                }
                data.insert(
                    "options".into(),
                    options(&scope, &[], &forms, Some(&record)).await?,
                );
            }
            if scope.wants("record") {
                data.insert("record".into(), record);
            }
            "resource.detail"
        }
    };
    let mut props = Map::new();
    props.insert("resource".into(), json!(described.handle()));
    props.insert("data".into(), Value::Object(data));
    Ok(view(view_name, props))
}

/// The resource and the view a screen shows: an extension's by its path parameters, a core one by
/// its fixed screen names.
fn resolve_screen<'a>(
    descriptions: &'a Descriptions,
    request: &Request<'_>,
) -> Result<(&'a Described, ViewKind), Error> {
    let name = request.screen.name;
    let generic = match name {
        "resource.index" => Some(ViewKind::Index),
        "resource.create" => Some(ViewKind::Create),
        "resource.detail" => Some(ViewKind::Detail),
        _ => None,
    };
    if let Some(kind) = generic {
        let handle = format!(
            "{}.{}",
            request.param("namespace"),
            request.param("resource")
        );
        return descriptions
            .find(&handle)
            .filter(|described| described.namespace.is_some())
            .map(|described| (described, kind))
            .ok_or_else(|| not_found("resource", &handle));
    }
    for described in descriptions.iter() {
        if described.namespace.is_some() {
            continue;
        }
        let [index, create, detail] = described.resource.screens();
        for (screen, kind) in [
            (index, ViewKind::Index),
            (create, ViewKind::Create),
            (detail, ViewKind::Detail),
        ] {
            if screen == Some(name) {
                return Ok((described, kind));
            }
        }
    }
    Err(not_found("screen", name))
}

/// The record key of a detail screen: the one path parameter that is no site, namespace or
/// resource.
fn record_param(request: &Request<'_>) -> Option<String> {
    request
        .params
        .iter()
        .find(|(name, _)| !matches!(name.as_str(), "site" | "namespace" | "resource"))
        .map(|(_, value)| value.clone())
}

/// What the references of a load resolve against.
struct Scope<'a, 'b> {
    cx: &'a LoadCx,
    request: &'a Request<'b>,
    record_id: Option<&'a str>,
    /// The current site of a `site` resource.
    site: Option<&'a str>,
}

impl Scope<'_, '_> {
    /// Whether `only` asks for this member of `data`; every member without `only`, or with
    /// `data` in it.
    fn wants(&self, member: &str) -> bool {
        self.request.wants("data") || self.request.wants(member)
    }

    /// A value reference resolved on the server; `None` for one only the browser knows.
    fn resolve(&self, value: &Ref, record: Option<&Value>) -> Option<Value> {
        match value {
            Ref::Value(literal) => Some(literal.clone()),
            Ref::CurrentUser => Some(json!(self.cx.current.user.to_string())),
            Ref::CurrentSite => self.request.params.get("site").map(|site| json!(site)),
            Ref::Param(name) => {
                if *name == "id" {
                    self.record_id.map(|id| json!(id))
                } else {
                    self.request.params.get(*name).map(|value| json!(value))
                }
            }
            Ref::Record(path) => record.and_then(|record| member(record, path)).cloned(),
            _ => None,
        }
    }
}

/// The member at a dot-separated path.
fn member<'v>(value: &'v Value, path: &str) -> Option<&'v Value> {
    path.split('.').try_fold(value, |value, key| value.get(key))
}

/// The fixed input of a table, with the current site of a `site` resource.
fn table_input(scope: &Scope<'_, '_>, table: &Table, record: Option<&Value>) -> Value {
    let mut input = Map::new();
    for (key, value) in &table.input {
        if let Some(value) = scope.resolve(value, record) {
            input.insert((*key).to_owned(), value);
        }
    }
    if let Some(site) = scope.site {
        input.insert("site".into(), json!(site));
    }
    Value::Object(input)
}

/// The index read's page: its fixed input, the search, the page, the sort and the filters of the
/// query.
async fn index_rows(scope: &Scope<'_, '_>, table: &Table) -> Result<Value, Error> {
    let request = scope.request;
    let mut input = table_input(scope, table, None);
    if table.search.is_some()
        && let Some(q) = request.query("q")
    {
        input["q"] = json!(q);
    }
    if let Some(page) = request.query("page") {
        input["page"] = page
            .parse::<u64>()
            .map_or_else(|_| json!(page), |page| json!(page));
    }
    if let Some((keys, default)) = &table.sort {
        let wanted = request.query("sort").filter(|sort| {
            let key = sort.strip_prefix('-').unwrap_or(sort);
            keys.contains(&key)
        });
        input["sort"] = json!(wanted.unwrap_or(default));
    }
    for filter in &table.filters {
        if let Some(value) = request.query(filter.key)
            && accepts(filter, value)
        {
            input[filter.input_key()] = typed(filter.value, value);
        }
    }
    run_read(scope.cx, table.read, input).await
}

/// The names of a JSON Schema `type`: one name or a list of them.
fn type_names(types: Option<&Value>) -> Vec<&str> {
    match types {
        Some(Value::String(name)) => vec![name.as_str()],
        Some(Value::Array(names)) => names.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

/// A query value as the read's input takes it: `true` and `false` for a `boolean` input, a number
/// for an `integer` one (`value_type`), else the text. The URL holds every filter value as text.
fn typed(value_type: &str, value: &str) -> Value {
    match (value_type, value) {
        ("boolean", "true") => json!(true),
        ("boolean", "false") => json!(false),
        ("integer", _) => value
            .parse::<i64>()
            .map_or_else(|_| json!(value), |number| json!(number)),
        _ => json!(value),
    }
}

/// The type a query value takes in the input `key` of a read with the input schema `schema`:
/// `boolean`, `integer` (an integer or number input) or `string`.
pub(crate) fn value_type(schema: Option<&Value>, key: &str) -> &'static str {
    let types = schema
        .and_then(|schema| schema.get("properties"))
        .and_then(|properties| properties.get(key))
        .map(|property| {
            let mut types: Vec<&str> = type_names(property.get("type"));
            for variant in property
                .get("anyOf")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                types.extend(type_names(variant.get("type")));
            }
            types
        })
        .unwrap_or_default();
    if types.contains(&"boolean") {
        "boolean"
    } else if types.contains(&"integer") || types.contains(&"number") {
        "integer"
    } else {
        "string"
    }
}

/// Whether a filter takes a query value: one of its fixed options, an RFC 3339 instant for a date
/// filter, any value for the other option sources.
fn accepts(filter: &Filter, value: &str) -> bool {
    match filter.kind {
        FilterKind::DateFrom | FilterKind::DateTo => {
            value.parse::<laravel::time::Timestamp>().is_ok()
        }
        _ => match &filter.options {
            Some(Options::Fixed(items)) => items
                .iter()
                .any(|(option, _)| !option.is_empty() && *option == value),
            _ => true,
        },
    }
}

/// The forms of a table's controls.
fn control_forms(table: &Table) -> Vec<&Form> {
    table
        .row_controls
        .iter()
        .chain(&table.header_controls)
        .filter(|control| !matches!(control.kind, ControlKind::Create))
        .filter_map(|control| control.form.as_ref())
        .collect()
}

/// `data.options`: the items of every `Options::Read` of the filters and of the forms' fields,
/// by key or input, and `roles` for a form with the role assignments widget.
async fn options(
    scope: &Scope<'_, '_>,
    filters: &[Filter],
    forms: &[&Form],
    record: Option<&Value>,
) -> Result<Value, Error> {
    let mut out = Map::new();
    for filter in filters {
        if let Some(Options::Read { name, input, .. }) = &filter.options {
            let input = read_input(scope, input, record);
            out.insert(
                filter.key.to_owned(),
                run_read(scope.cx, name, input).await?,
            );
        }
    }
    for form in forms {
        for field in &form.fields {
            if let Some(Options::Read { name, input, .. }) = &field.options {
                let input = read_input(scope, input, record);
                out.insert(
                    field.input.to_owned(),
                    run_read(scope.cx, name, input).await?,
                );
            }
            if field.kind == FieldKind::Widget(Widget::RoleAssignments)
                && !out.contains_key("roles")
            {
                out.insert(
                    "roles".into(),
                    run_read(scope.cx, "role_list", json!({})).await?,
                );
            }
        }
    }
    Ok(Value::Object(out))
}

fn read_input(
    scope: &Scope<'_, '_>,
    input: &[(&'static str, Ref)],
    record: Option<&Value>,
) -> Value {
    let mut out = Map::new();
    for (key, value) in input {
        if let Some(value) = scope.resolve(value, record) {
            out.insert((*key).to_owned(), value);
        }
    }
    Value::Object(out)
}

/// Runs a read of the registry or one of the admin-only reads, as the principal.
async fn run_read(cx: &LoadCx, name: &str, input: Value) -> Result<Value, Error> {
    match name {
        describe::AUDIT_ACTORS => describe::run_audit_actors(&cx.runtime, &cx.principal).await,
        describe::DESCRIBE => {
            describe::run_describe(&cx.runtime, &cx.principal, cx.current.user).await
        }
        super::refs::NAME => super::refs::run(&cx.runtime, &cx.principal, input).await,
        _ => cx.read(name, input).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_value_takes_the_type_of_the_read_input() {
        let schema = json!({ "properties": {
            "active": { "type": ["boolean", "null"] },
            "kind": { "type": "string" },
            "count": { "anyOf": [{ "type": "integer" }, { "type": "null" }] }
        } });
        let typed = |key: &str, value: &str| typed(value_type(Some(&schema), key), value);
        assert_eq!(typed("active", "true"), json!(true));
        assert_eq!(typed("active", "false"), json!(false));
        assert_eq!(typed("kind", "true"), json!("true"));
        assert_eq!(typed("count", "3"), json!(3));
        assert_eq!(typed("count", "x"), json!("x"));
        assert_eq!(value_type(None, "active"), "string");
    }
}
