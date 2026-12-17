//! Oxleaf's own resources: the screens for users, roles, agent tokens, the audit log, redirects
//! and the trash, described with the builder types of [`super::resource`] and the keys of the
//! admin's catalogue. They have no namespace and no sidebar group; their links stay among the
//! admin's management items.

use laravel::config::mail::{Mail, MailerConfig};
use serde_json::json;

use super::resource::{
    Column, Cond, Confirm, Control, Core, Detail, Dot, Filter, Form, FormField, LabelSource,
    LinkTarget, Options, Ref, Resource, Section, ShowOnce, Success, Table, Text, Then, Tone,
    Widget,
};
use crate::action::Permission;
use crate::auth::{Capability, LeafAction};
use crate::schema::{FieldType, LinkType};

fn key(key: &'static str) -> Text {
    Text::key(key)
}

const fn fixed(
    site: bool,
    screens: [Option<&'static str>; 3],
    paths: [Option<&'static str>; 3],
    fault: Option<&'static str>,
) -> Core {
    Core {
        site,
        screens,
        paths,
        fault,
    }
}

/// The six core descriptions, in the order `resource_describe` lists them.
pub(crate) fn core(mail: &Mail) -> Vec<Resource> {
    vec![
        users(mail),
        roles(),
        tokens(),
        audit(),
        redirects(),
        trash(),
    ]
}

fn never() -> Text {
    key("common.never")
}

fn assignments_field() -> FormField {
    FormField::widget(
        Widget::RoleAssignments,
        "assignments",
        key("users.assignments"),
    )
}

fn token_table(read_input: Option<Ref>, revoke_needs: Option<Permission>) -> Table {
    let mut table = Table::read("token_list");
    if let Some(user) = read_input {
        table = table.input("user", user);
    }
    let mut revoke = Control::dispatch("token_revoke", key("tokens.revoke"))
        .input("token", Ref::Row("id"))
        .confirm(
            Confirm::new(key("tokens.revoke.title").arg("name", Ref::Row("name")))
                .text(key("tokens.revoke.text"))
                .danger(),
        )
        .success(Success::new().then(Then::Reload));
    if let Some(need) = revoke_needs {
        revoke = revoke.needs([need]);
    }
    table
        .column(Column::text("name", key("account.name")).with_badge(
            Cond::Eq(Ref::Row("scopes_exceeded"), json!(true)),
            Tone::Warning,
            key("tokens.scopesExceeded"),
        ))
        .column(Column::widget(
            Widget::ScopeMatrix,
            "scopes",
            key("tokens.col.scopes"),
        ))
        .column(Column::datetime("created_at", key("tokens.col.created")))
        .column(Column::datetime("last_used_at", key("tokens.col.lastUsed")).null_text(never()))
        .column(
            Column::datetime("expires_at", key("tokens.expires"))
                .with_badge(
                    Cond::Eq(Ref::Row("expiry.state"), json!("soon")),
                    Tone::Warning,
                    key("tokens.expiresSoon").arg("n", Ref::Row("expiry.days_left")),
                )
                .with_badge(
                    Cond::Eq(Ref::Row("expiry.state"), json!("expired")),
                    Tone::Danger,
                    key("tokens.expired"),
                ),
        )
        .row_control(revoke)
        .empty(key("tokens.empty"))
}

fn users(mail: &Mail) -> Resource {
    let invitation = if matches!(mail.mailers.get(&mail.default), Some(MailerConfig::Log)) {
        "users.invitationLogged"
    } else {
        "users.invited"
    };
    let status = |value: &'static str| Cond::Eq(Ref::Record("status"), json!(value));
    let invite = Form::create("user_invite")
        .page()
        .field(FormField::of(FieldType::Text, "name", key("account.name")).required())
        .field(FormField::of(FieldType::Email, "email", key("account.email")).required())
        .field(
            FormField::of(FieldType::Select, "admin_language", key("account.language"))
                .options(Options::Enum("language"))
                .default(json!("en")),
        )
        .field(assignments_field().required())
        .titled(key("users.invite"))
        .submit(key("users.sendInvitation"))
        .success(
            Success::toast(key(invitation).arg("email", Ref::Input("email"))).then(Then::ToIndex),
        );
    // No client check for an empty list: the server refuses it, the last administrator's
    // conflict first, which the form shows in its own words.
    let update = Form::update("user_update")
        .version("version")
        .inline()
        .field(FormField::of(FieldType::Text, "name", key("account.name")).required())
        .field(assignments_field())
        .submit(key("resource.submit"))
        .error("conflict:last_administrator", key("users.lastAdmin"));
    Resource::new("users", key("nav.users"))
        .singular(key("users.singular"))
        .needs([Permission::Capability(Capability::UsersManage)])
        .title("name")
        .audit_target(crate::audit::TargetKind::User)
        .index(
            Table::read("user_list")
                .search(key("users.search"))
                .column(
                    Column::text("name", key("account.name"))
                        .link_to_detail()
                        .avatar(),
                )
                .column(Column::text("email", key("account.email")))
                .column(Column::widget(
                    Widget::RoleAssignments,
                    "assignments",
                    key("nav.roles"),
                ))
                .column(
                    Column::label(
                        "status",
                        LabelSource::Enum("userStatus"),
                        key("list.status"),
                    )
                    .dots(&[
                        ("active", Dot::Positive),
                        ("invited", Dot::Pending),
                        ("deactivated", Dot::Neutral),
                    ]),
                )
                .column(
                    Column::datetime("last_sign_in_at", key("users.col.lastSignIn"))
                        .null_text(never()),
                )
                .header_control(Control::create().label(key("users.invite")))
                .header_control(Control::link(
                    key("nav.roles"),
                    LinkTarget::Resource("roles"),
                ))
                .filtered_empty(key("users.filteredEmpty")),
        )
        .create(invite)
        .detail(
            Detail::read("user_get", "user")
                .header_control(
                    Control::dispatch("invitation_resend", key("users.resend"))
                        .input("user", Ref::Record("id"))
                        .visible_when(status("invited"))
                        .success(Success::toast(
                            key(invitation).arg("email", Ref::Record("email")),
                        )),
                )
                .header_control(
                    Control::dispatch("user_deactivate", key("users.deactivate"))
                        .input("user", Ref::Record("id"))
                        .visible_when(Cond::Ne(Ref::Record("status"), json!("deactivated")))
                        .disabled_when(
                            Cond::IsCurrentUser(Ref::Record("id")),
                            key("users.deactivateSelf"),
                        )
                        .confirm(
                            Confirm::new(
                                key("users.deactivate.title").arg("name", Ref::Record("name")),
                            )
                            .confirm_label(key("users.deactivate.confirm")),
                        ),
                )
                .header_control(
                    Control::dispatch("user_reactivate", key("users.reactivate"))
                        .input("user", Ref::Record("id"))
                        .visible_when(status("deactivated"))
                        .confirm(
                            Confirm::new(
                                key("users.reactivate.title").arg("name", Ref::Record("name")),
                            )
                            .confirm_label(key("users.reactivate.confirm")),
                        ),
                )
                .tab("roles", key("nav.roles"), vec![Section::Form(update)])
                .tab(
                    "tokens",
                    key("users.tab.tokens"),
                    vec![Section::Related {
                        name: "tokens",
                        heading: None,
                        table: token_table(
                            Some(Ref::Param("id")),
                            Some(Permission::Capability(Capability::TokensManageAll)),
                        ),
                    }],
                ),
        )
        .core(fixed(
            false,
            [Some("users"), Some("user.invite"), Some("user.detail")],
            [Some("/users"), Some("/users/invite"), Some("/users/{id}")],
            Some("users.load"),
        ))
}

fn roles() -> Resource {
    let action = |value: &'static str, label: &'static str| (value, key(label));
    Resource::new("roles", key("nav.roles"))
        .singular(key("roles.singular"))
        .needs([Permission::Capability(Capability::UsersManage)])
        .record_key("handle")
        .title("label")
        .index(
            Table::read("role_list")
                .intro(key("roles.intro"))
                .column(Column::text("label", key("roles.singular")).link_to_detail())
                .column(Column::text("description", key("roles.col.description")))
                .column(Column::number("user_count", key("nav.users"))),
        )
        .detail(
            Detail::read("role_get", "role")
                .section(Section::Checklist {
                    heading: key("roles.leafActions"),
                    member: "leaf_actions",
                    rows: vec![
                        action("view", "leafAction.view"),
                        action("edit", "leafAction.edit"),
                        action("publish", "leafAction.publish"),
                        action("delete", "leafAction.delete"),
                        action("move", "leafAction.move"),
                    ],
                    yes: key("roles.allowed"),
                    no: key("roles.notAllowed"),
                })
                .section(Section::List {
                    heading: key("roles.capabilities"),
                    member: "capabilities",
                    source: LabelSource::Capability,
                })
                .section(Section::Table {
                    heading: key("roles.assignedTo"),
                    member: "assigned_to",
                    columns: vec![
                        Column::text("name", key("account.name")),
                        Column::template("{scope.site}", key("roles.col.scope"))
                            .fallback("{scope.site_group}"),
                    ],
                }),
        )
        .core(fixed(
            false,
            [Some("roles"), None, Some("role.detail")],
            [Some("/roles"), None, Some("/roles/{id}")],
            None,
        ))
}

fn tokens() -> Resource {
    let days = |n: i64, value: &'static str| {
        (
            value,
            key("tokens.expiresIn").arg("n", Ref::Value(json!(n))),
        )
    };
    let create = Control::dispatch("token_create", key("tokens.create"))
        .form(
            Form::create("token_create")
                .dialog(key("tokens.create"))
                .field(FormField::of(FieldType::Text, "name", key("account.name")).required())
                .field(
                    FormField::of(FieldType::Select, "expires_in_days", key("tokens.expires"))
                        .options(Options::Fixed(vec![
                            days(7, "7"),
                            days(30, "30"),
                            days(90, "90"),
                            days(365, "365"),
                        ]))
                        .default(json!(30))
                        .required(),
                )
                .field(
                    FormField::widget(Widget::ScopeMatrix, "scopes", key("tokens.col.scopes"))
                        .required(),
                )
                .submit(key("tokens.submit")),
        )
        .result(
            ShowOnce::new("secret", key("tokens.token"))
                .text(key("tokens.copyOnce"))
                .copy(key("tokens.copy"))
                .copied(key("tokens.copied")),
        )
        .success(Success::new().then(Then::Reload));
    Resource::new("tokens", key("nav.tokens"))
        .singular(key("tokens.token"))
        .needs([Permission::SelfService])
        .title("name")
        .audit_target(crate::audit::TargetKind::Token)
        .index(
            token_table(None, None)
                .intro(key("tokens.intro"))
                .header_control(create),
        )
        .core(fixed(
            false,
            [Some("account.tokens"), None, None],
            [Some("/account/tokens"), None, None],
            Some("tokens.load"),
        ))
}

fn audit() -> Resource {
    let all = || ("", key("list.filterAllOptions"));
    Resource::new("audit", key("nav.audit"))
        .singular(key("audit.singular"))
        .needs([Permission::Capability(Capability::AuditView)])
        .record_key("seq")
        .index(
            Table::read("audit_list")
                .filter(Filter::combobox(
                    "actor",
                    key("audit.col.actor"),
                    Options::Read {
                        name: "audit_actor_list",
                        input: Vec::new(),
                        value: "value",
                        label: "label",
                    },
                ))
                .filter(Filter::radio(
                    "actor_type",
                    key("audit.filter.actorType"),
                    Options::Fixed(vec![
                        all(),
                        ("person", key("audit.people")),
                        ("agent", key("audit.agents")),
                    ]),
                ))
                .filter(Filter::select(
                    "action",
                    key("audit.col.action"),
                    Options::AuditCodes,
                ))
                .filter(Filter::select(
                    "site",
                    key("audit.col.site"),
                    Options::Sites,
                ))
                .filter(Filter::combobox(
                    "leaf",
                    key("audit.col.item"),
                    Options::Read {
                        name: "leaf_search",
                        input: Vec::new(),
                        value: "leaf",
                        label: "title",
                    },
                ))
                .filter(Filter::date_from("from", key("audit.filter.from")))
                .filter(Filter::date_to("to", key("audit.filter.to")))
                .column(Column::datetime("at", key("audit.col.time")))
                .column(Column::actor("actor", key("audit.col.actor")))
                .column(Column::label(
                    "source",
                    LabelSource::Enum("source"),
                    key("audit.col.source"),
                ))
                .column(Column::label(
                    "code",
                    LabelSource::AuditCode,
                    key("audit.col.action"),
                ))
                .column(
                    Column::target("target", "site", key("audit.col.item")).secondary_text(
                        key("trash.emptiedItem").arg("n", Ref::Row("details.count")),
                        Cond::Eq(Ref::Row("code"), json!("trash_emptied")),
                    ),
                )
                .column(
                    Column::label("site", LabelSource::Site, key("audit.col.site"))
                        .null_text(key("common.dash")),
                )
                .row_control(Control::panel(Widget::AuditEntry, key("audit.details")))
                .empty(key("audit.empty"))
                .filtered_empty(key("audit.filteredEmpty")),
        )
        .core(fixed(
            false,
            [Some("audit"), None, None],
            [Some("/audit"), None, None],
            Some("audit.load"),
        ))
}

fn redirects() -> Resource {
    let fields = |form: Form| {
        form.field(FormField::of(FieldType::Text, "from", key("redirects.col.from")).required())
            .field(
                FormField::of(FieldType::Link, "to", key("redirects.col.to"))
                    .link_types(&[LinkType::Page, LinkType::Url], true)
                    .required(),
            )
            .field(
                FormField::of(FieldType::Select, "type", key("redirects.col.type"))
                    .options(Options::Enum("redirect.type"))
                    .default(json!(301)),
            )
            .submit(key("resource.submit"))
    };
    let all = || ("", key("list.filterAllOptions"));
    Resource::new("redirects", key("nav.redirects"))
        .singular(key("redirects.singular"))
        .needs([Permission::Capability(Capability::RedirectsView)])
        .title("from")
        .audit_target(crate::audit::TargetKind::Redirect)
        .index(
            Table::read("redirect_list")
                .search(key("redirects.search"))
                .filter(Filter::radio(
                    "origin",
                    key("redirects.origin"),
                    Options::Fixed(vec![
                        all(),
                        ("automatic", key("redirect.origin.automatic")),
                        ("manual", key("redirect.origin.manual")),
                    ]),
                ))
                .column(Column::text("from", key("redirects.col.from")))
                .column(
                    Column::template("{leaf.title} ({leaf.path})", key("redirects.col.to"))
                        .fallback("{to.url}"),
                )
                .column(Column::label(
                    "type",
                    LabelSource::Enum("redirect.type"),
                    key("redirects.col.type"),
                ))
                .column(Column::label(
                    "origin",
                    LabelSource::Enum("redirect.origin"),
                    key("redirects.origin"),
                ))
                .column(Column::datetime("created_at", key("redirects.col.created")))
                .header_control(
                    Control::create()
                        .label(key("redirects.new"))
                        .input("site", Ref::CurrentSite),
                )
                .row_control(
                    Control::dispatch("redirect_update", key("redirects.editAction"))
                        .input("redirect", Ref::Row("id"))
                        .visible_when(Cond::Eq(Ref::Row("origin"), json!("manual")))
                        .form(fields(
                            Form::update("redirect_update").dialog(key("redirects.editTitle")),
                        ))
                        .success(Success::toast(key("toast.saved"))),
                )
                .row_control(
                    Control::dispatch("redirect_delete", key("redirects.deleteAction"))
                        .input("redirect", Ref::Row("id"))
                        .confirm(
                            Confirm::new(
                                key("redirects.delete.title").arg("path", Ref::Row("from")),
                            )
                            .danger(),
                        ),
                )
                .empty(key("redirects.empty").arg("site", Ref::CurrentSite))
                .filtered_empty(key("redirects.filteredEmpty")),
        )
        .create(
            fields(Form::create("redirect_create").dialog(key("redirects.new")))
                .success(Success::toast(key("redirects.created"))),
        )
        .core(fixed(
            true,
            [Some("redirects"), None, None],
            [Some("/sites/{site}/redirects"), None, None],
            Some("redirects.load"),
        ))
}

/// The member of the trash screen's `data` beside `rows`: the number of items in the whole trash,
/// install-wide, which "Empty trash" removes whatever the filters show and whatever the principal
/// may restore (UX 5.27 flow 2). The loader adds it for a holder of `trash.empty`.
pub(crate) const TRASH_TOTAL: &str = "trash_total";

fn trash() -> Resource {
    let detail = |name: &'static str| Ref::Data(name);
    Resource::new("trash", key("nav.trash"))
        .singular(key("trash.col.item"))
        .needs([
            Permission::Leaf(LeafAction::Delete),
            Permission::Capability(Capability::AssetsDelete),
        ])
        .title("label")
        .index(
            Table::read("trash_list")
                .intro(key("trash.intro"))
                .search(key("trash.search"))
                .filter(Filter::radio(
                    "kind",
                    key("trash.showFilter"),
                    Options::Fixed(vec![
                        ("", key("list.filterAllOptions")),
                        ("leaf", key("trash.kind.leaf")),
                        ("asset", key("trash.kind.assets")),
                    ]),
                ))
                .filter(
                    Filter::select("group", key("trash.group"), Options::SiteGroups)
                        .maps_to("site_group"),
                )
                .column(Column::text("label", key("trash.col.item")).secondary_text(
                    key("trash.children").arg("n", Ref::Row("child_count")),
                    Cond::Ne(Ref::Row("child_count"), json!(0)),
                ))
                .column(
                    Column::label(
                        "content_type",
                        LabelSource::ContentType,
                        key("trash.col.type"),
                    )
                    .null_text(key("trash.typeAsset")),
                )
                .column(
                    Column::label("site_group", LabelSource::SiteGroup, key("trash.col.group"))
                        .null_text(key("trash.group.all")),
                )
                .column(Column::actor("trashed_by", key("trash.col.deletedBy")))
                .column(Column::datetime("trashed_at", key("trash.col.deletedAt")))
                .column(Column::days_until("purge_at", key("trash.col.purgeIn")))
                .header_control(
                    Control::dispatch("trash_empty", key("trash.empty"))
                        .confirm(
                            Confirm::new(key("trash.empty.title"))
                                .text(key("trash.empty.text").arg("n", Ref::Data(TRASH_TOTAL)))
                                .confirm_label(key("trash.empty"))
                                .danger(),
                        )
                        .disabled_when(
                            Cond::Eq(Ref::Data(TRASH_TOTAL), json!(0)),
                            key("trash.empty.disabled"),
                        )
                        .success(Success::toast(key("trash.emptied"))),
                )
                .row_control(
                    Control::dispatch("leaf_restore", key("trash.restore"))
                        .by(
                            "kind",
                            vec![("leaf", "leaf_restore"), ("asset", "asset_restore")],
                        )
                        .input("leaf", Ref::Row("id"))
                        .input("asset", Ref::Row("id"))
                        .disabled_when(
                            Cond::NotNull(Ref::Row("blocked_by")),
                            key("trash.restoreParentFirst")
                                .arg("parent", Ref::Row("blocked_by.label")),
                        )
                        .success(
                            Success::toast(key("trash.restored").arg("item", Ref::Row("label")))
                                .then(Then::RemoveRow),
                        )
                        .error(
                            "conflict:slug_taken",
                            key("trash.restoreConflict")
                                .arg("item", detail("error.details.item"))
                                .arg("path", detail("error.details.path"))
                                .arg("site", detail("error.details.site")),
                        ),
                )
                .empty(key("trash.isEmpty"))
                .filtered_empty(key("trash.filteredEmpty"))
                .caption(key("trash.caption")),
        )
        .core(fixed(
            false,
            [Some("trash"), None, None],
            [Some("/trash"), None, None],
            Some("trash.load"),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::admin::resource::Cx;

    #[test]
    fn invite_and_resend_distinguish_the_log_transport_even_under_an_alias() {
        let mut mail = Mail::default();
        mail.add_mailer("local", MailerConfig::Log);
        let cx = Cx {
            language: Some("en"),
            action: &|_| None,
            enums: &|_| Vec::new(),
        };
        for (mailer, expected) in [
            ("log", "users.invitationLogged"),
            ("local", "users.invitationLogged"),
            ("resend", "users.invited"),
        ] {
            mail.default = mailer.to_owned();
            let description = users(&mail).json(None, &cx);
            assert_eq!(description["create"]["success"]["toast"]["key"], expected);
            assert_eq!(
                description["detail"]["header_controls"][0]["success"]["toast"]["key"],
                expected
            );
        }
    }
}
