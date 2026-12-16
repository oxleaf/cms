//! AUDLOG: the audit log.
//!
//! AC-AUDLOG-17 is a static check (`tests/harness/checks/editorial.checks.ts`). The ACs of the
//! reads `audit_list` and `audit_get` run through the read registry as a principal (the end of this
//! file). The tests without an AC ID test what the audit ACs stand on, through `AuditLog` itself:
//! the store (`append`, `list`, `get`), the ten entries of the UX seed, the target states, and with
//! the real table that one transaction covers storage and the audit log and that the sequence
//! number grows in insertion order. Every test runs on both databases.

use std::sync::Arc;

use laravel::time::Timestamp;
use oxleaf::action::Source;
use oxleaf::audit::{
    ActorKind, ActorRef, ActorType, AuditCode, AuditEntry, AuditList, AuditLog, AuditTargetDraft,
    NewAuditEntry, TargetKind, TargetState,
};
use oxleaf::id::{LeafId, RevisionId, TokenId, UserId};
use oxleaf::storage::{
    DocKind, DraftWrite, NewRevision, Stamp, StampActor, StampNames, StampSource, Variant,
};
use oxleaf::testing::{Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

fn at(text: &str) -> Timestamp {
    text.parse().expect("a time")
}

fn log(app: &TestApp) -> Arc<AuditLog> {
    app.resolve::<AuditLog>()
}

fn user(name: &str) -> UserId {
    UserId::from_uuid(fixture_id(name)).expect("never nil")
}

fn leaf(name: &str) -> LeafId {
    LeafId::from_uuid(fixture_id(name)).expect("never nil")
}

/// `ada` as an audit actor.
fn ada() -> ActorRef {
    ActorRef {
        namespace: None,
        kind: ActorKind::User,
        user: Some(user("user.ada")),
        name: Some("Ada Admin".to_owned()),
        token: None,
        token_name: None,
    }
}

/// A stamp of `paula` in the admin at the fixture's now.
fn paula_stamp() -> Stamp {
    Stamp {
        actor: StampActor::User(user("user.paula")),
        source: StampSource::Admin,
        at: at("2026-12-01T12:00:00Z"),
        names: StampNames {
            user: Some(user("user.paula")),
            name: Some("Paula Publisher".to_owned()),
            token_name: None,
        },
    }
}

/// An entry by `ada` in the admin at `at`, numbered `n` in its details.
fn numbered(at_text: &str, n: u32) -> NewAuditEntry {
    NewAuditEntry {
        at: at(at_text),
        actor: ada(),
        source: Source::Admin,
        code: AuditCode::Updated,
        action: "UpdateLeaf".to_owned(),
        target: Some(AuditTargetDraft {
            kind: TargetKind::Leaf,
            id: Some(fixture_id("leaf.contact")),
            label: "Contact".to_owned(),
        }),
        site: Some("demo-en".to_owned()),
        site_group: Some("demo".to_owned()),
        details: json!({ "n": n }),
    }
}

async fn list(app: &TestApp, filter: AuditList) -> Vec<AuditEntry> {
    log(app).list(filter).await.expect("a page").items
}

fn codes(entries: &[AuditEntry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.code.as_str()).collect()
}

fn issue_pointer(error: &Error) -> Option<String> {
    match &error.data {
        oxleaf::action::ErrorData::InvalidInput { issues } => {
            issues.first().map(|issue| issue.pointer.clone())
        }
        _ => None,
    }
}

/// What a test compares of one entry: seq, time, target label, site, source, code, action.
type Row<'a> = (
    u64,
    String,
    String,
    Option<String>,
    Source,
    &'a str,
    &'a str,
);

#[laravel::test]
async fn the_ux_seed_holds_the_ten_entries_of_admin_ux_4_10() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let page = log(&app).list(AuditList::default()).await.expect("a page");

    assert_eq!((page.total, page.page, page.per_page), (10, 1, 50));
    let rows: Vec<Row<'_>> = page
        .items
        .iter()
        .map(|entry| {
            (
                entry.seq,
                entry.at.to_string(),
                entry
                    .target
                    .as_ref()
                    .map(|target| target.label.clone())
                    .unwrap_or_default(),
                entry.site.clone(),
                entry.source,
                entry.code.as_str(),
                entry.action.as_str(),
            )
        })
        .collect();
    let row = |seq, at: &str, label: &str, site: Option<&str>, source, code, action| {
        (
            seq,
            at.parse::<Timestamp>().expect("a time").to_string(),
            label.to_owned(),
            site.map(str::to_owned),
            source,
            code,
            action,
        )
    };
    let en = Some("demo-en");
    assert_eq!(
        rows,
        [
            row(
                10,
                "2026-11-30T16:00:00Z",
                "Ivy Invited",
                None,
                Source::Cli,
                "user_invited",
                "InviteUser"
            ),
            row(
                9,
                "2026-11-29T09:00:00Z",
                "Spring campaign",
                en,
                Source::Admin,
                "scheduled_publish",
                "ScheduleLeaf"
            ),
            row(
                8,
                "2026-11-28T14:00:00Z",
                "Services",
                en,
                Source::Admin,
                "updated",
                "UpdateLeaf"
            ),
            row(
                7,
                "2026-11-27T07:15:00Z",
                "Hello Oxleaf",
                en,
                Source::Mcp,
                "updated",
                "UpdateLeaf"
            ),
            row(
                6,
                "2026-11-26T12:00:00Z",
                "Content agent",
                None,
                Source::Admin,
                "token_created",
                "CreateToken"
            ),
            row(
                5,
                "2026-11-25T10:00:00Z",
                "hero-mountains.jpg",
                None,
                Source::Admin,
                "asset_uploaded",
                "CreateAsset"
            ),
            row(
                4,
                "2026-11-21T08:30:00Z",
                "Hello Oxleaf",
                en,
                Source::Admin,
                "published",
                "PublishLeaf"
            ),
            row(
                3,
                "2026-11-21T08:00:00Z",
                "Hello Oxleaf",
                en,
                Source::Admin,
                "created",
                "CreateLeaf"
            ),
            row(
                2,
                "2026-11-20T09:30:00Z",
                "Services",
                en,
                Source::Admin,
                "published",
                "PublishLeaf"
            ),
            row(
                1,
                "2026-11-20T09:00:00Z",
                "Services",
                en,
                Source::Admin,
                "created",
                "CreateLeaf"
            ),
        ]
    );
    let actors: Vec<(&str, Option<&str>, Option<&str>)> = page
        .items
        .iter()
        .map(|entry| {
            (
                entry.actor.kind.as_str(),
                entry.actor.name.as_deref(),
                entry.actor.token_name.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        actors,
        [
            ("user", Some("Ada Admin"), None),
            ("user", Some("Paula Publisher"), None),
            ("user", Some("Eddie Editor"), None),
            ("token", Some("Paula Publisher"), Some("Content agent")),
            ("user", Some("Paula Publisher"), None),
            ("user", Some("Ada Admin"), None),
            ("user", Some("Paula Publisher"), None),
            ("user", Some("Ada Admin"), None),
            ("user", Some("Paula Publisher"), None),
            ("user", Some("Ada Admin"), None),
        ]
    );
    // Leaf targets carry their site group; the others none.
    for entry in &page.items {
        let is_leaf = entry
            .target
            .as_ref()
            .is_some_and(|target| target.kind == TargetKind::Leaf);
        assert_eq!(
            entry.site_group.as_deref(),
            is_leaf.then_some("demo"),
            "{}",
            entry.seq
        );
        assert_eq!(
            entry.target.as_ref().map(|target| target.state),
            Some(TargetState::Exists),
            "{}",
            entry.seq
        );
    }
}

#[laravel::test]
async fn an_entry_reads_back_in_the_json_form_of_editorial_access_14_2() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let eight = log(&app).get(8).await.expect("entry 8");
    let seven = log(&app).get(7).await.expect("entry 7");
    let ten = log(&app).get(10).await.expect("entry 10");

    assert_eq!(
        serde_json::to_value(&eight).expect("serializes"),
        json!({
            "seq": 8, "at": "2026-11-28T14:00:00Z",
            "actor": { "kind": "user", "user": fixture_id("user.eddie").to_string(), "name": "Eddie Editor" },
            "source": "admin", "code": "updated", "action": "UpdateLeaf",
            "target": {
                "kind": "leaf", "id": fixture_id("leaf.services").to_string(),
                "label": "Services", "state": "exists"
            },
            "site": "demo-en", "site_group": "demo",
            "details": {
                "changed_fields": ["blocks"], "slug_changed": false, "revision": 3,
                "previous_revision": 2, "synced_sites": []
            }
        })
    );
    assert_eq!(
        serde_json::to_value(&seven.actor).expect("serializes"),
        json!({
            "kind": "token",
            "user": fixture_id("user.paula").to_string(),
            "name": "Paula Publisher",
            "token": fixture_id("token.contentAgent").to_string(),
            "token_name": "Content agent"
        })
    );
    assert_eq!(
        serde_json::to_value(&ten).expect("serializes")["details"],
        json!({
            "assignments": [{ "panels": "all", "role": "editor", "scope": { "site_group": "demo" } }],
            "email": "ivy@oxleaf.test"
        })
    );
    // The first entries name the parent by its id, the asset entry its file.
    let one = log(&app).get(1).await.expect("entry 1");
    assert_eq!(
        one.details,
        json!({ "content_type": "page", "parent": fixture_id("leaf.home").to_string(), "revision": 1 })
    );
    let five = log(&app).get(5).await.expect("entry 5");
    assert_eq!(
        five.details,
        json!({ "file_type": "jpeg", "folder": "images", "size": 421_888 })
    );
    assert_eq!(
        five.target.map(|target| target.id),
        Some(Some(fixture_id("asset.heroMountains")))
    );
}

#[laravel::test]
async fn the_filters_combine_and_match_as_editorial_access_14_3_says() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let paula = fixture_id("user.paula");
    let agent = fixture_id("token.contentAgent");

    let by_paula = list(
        &app,
        AuditList {
            actor: Some(paula),
            ..AuditList::default()
        },
    )
    .await;
    let by_agent = list(
        &app,
        AuditList {
            actor: Some(agent),
            ..AuditList::default()
        },
    )
    .await;
    let agents = list(
        &app,
        AuditList {
            actor_type: Some(ActorType::Agent),
            ..AuditList::default()
        },
    )
    .await;
    let people = list(
        &app,
        AuditList {
            actor_type: Some(ActorType::Person),
            ..AuditList::default()
        },
    )
    .await;
    let published = list(
        &app,
        AuditList {
            action: Some(AuditCode::Published),
            ..AuditList::default()
        },
    )
    .await;
    let english = list(
        &app,
        AuditList {
            site: Some("demo-en".to_owned()),
            ..AuditList::default()
        },
    )
    .await;
    let services = list(
        &app,
        AuditList {
            leaf: Some(leaf("leaf.services")),
            ..AuditList::default()
        },
    )
    .await;
    let window = list(
        &app,
        AuditList {
            from: Some(at("2026-11-27T07:15:00Z")),
            to: Some(at("2026-11-28T14:00:00Z")),
            ..AuditList::default()
        },
    )
    .await;
    let wider = list(
        &app,
        AuditList {
            from: Some(at("2026-11-26T23:00:00Z")),
            to: Some(at("2026-11-28T23:00:00Z")),
            ..AuditList::default()
        },
    )
    .await;
    let paula_published = list(
        &app,
        AuditList {
            actor: Some(paula),
            action: Some(AuditCode::Published),
            ..AuditList::default()
        },
    )
    .await;

    // The entries of `paula`'s token do not match her identifier.
    assert_eq!(
        codes(&by_paula),
        [
            "scheduled_publish",
            "token_created",
            "published",
            "published"
        ]
    );
    assert_eq!(
        by_agent.iter().map(|entry| entry.seq).collect::<Vec<_>>(),
        [7]
    );
    assert_eq!(
        agents.iter().map(|entry| entry.seq).collect::<Vec<_>>(),
        [7]
    );
    assert_eq!(
        agents[0].actor.token,
        Some(TokenId::from_uuid(agent).expect("never nil"))
    );
    assert_eq!(people.len(), 9);
    assert_eq!(published.len(), 2);
    assert_eq!(english.len(), 7);
    assert_eq!(codes(&services), ["updated", "published", "created"]);
    // `from` is inclusive, `to` exclusive.
    assert_eq!(
        window.iter().map(|entry| entry.seq).collect::<Vec<_>>(),
        [7]
    );
    assert_eq!(
        wider.iter().map(|entry| entry.seq).collect::<Vec<_>>(),
        [8, 7]
    );
    assert_eq!(
        paula_published
            .iter()
            .map(|entry| entry.seq)
            .collect::<Vec<_>>(),
        [4, 2]
    );
}

#[laravel::test]
async fn an_unknown_site_and_page_0_are_invalid_input_and_a_page_past_the_end_is_empty() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let site = log(&app)
        .list(AuditList {
            site: Some("no-such-site".to_owned()),
            ..AuditList::default()
        })
        .await
        .expect_err("an unknown site");
    let zero = log(&app)
        .list(AuditList {
            page: Some(0),
            ..AuditList::default()
        })
        .await
        .expect_err("page 0");
    let past = log(&app)
        .list(AuditList {
            page: Some(2),
            ..AuditList::default()
        })
        .await
        .expect("page 2");

    assert_eq!(site.kind, ErrorKind::InvalidInput);
    assert_eq!(issue_pointer(&site).as_deref(), Some("/site"));
    assert_eq!(zero.kind, ErrorKind::InvalidInput);
    assert_eq!(issue_pointer(&zero).as_deref(), Some("/page"));
    assert_eq!(
        (past.items.len(), past.total, past.page, past.per_page),
        (0, 10, 2, 50)
    );
}

#[laravel::test]
async fn get_answers_not_found_for_a_number_no_entry_has() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = log(&app).get(999).await.expect_err("no entry 999");

    assert_eq!(error.kind, ErrorKind::NotFound);
    assert_eq!(
        error.to_json()["error"],
        json!({
            "kind": "not_found",
            "message": "No audit entry has the number 999.",
            "resource": "audit_entry",
            "id": "999"
        })
    );
    assert_eq!(log(&app).get(10).await.expect("entry 10").seq, 10);
}

#[laravel::test]
async fn a_committed_append_reads_back_with_every_member() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let entry = NewAuditEntry {
        at: at("2026-12-01T12:00:00Z"),
        actor: ActorRef {
            namespace: None,
            kind: ActorKind::Token,
            user: Some(user("user.paula")),
            name: Some("Paula Publisher".to_owned()),
            token: Some(TokenId::from_uuid(fixture_id("token.contentAgent")).expect("never nil")),
            token_name: Some("Content agent".to_owned()),
        },
        source: Source::Mcp,
        code: AuditCode::TrashEmptied,
        action: "EmptyTrash".to_owned(),
        target: None,
        site: None,
        site_group: None,
        details: json!({ "items": [{ "label": "Old promo", "kind": "leaf" }], "count": 1 }),
    };

    let mut tx = storage.begin().await.expect("a transaction");
    let seq = log(&app)
        .append(&mut tx, entry.clone())
        .await
        .expect("appended");
    tx.commit().await.expect("committed");
    let read = log(&app).get(seq).await.expect("the entry");
    let system = {
        let mut tx = storage.begin().await.expect("a transaction");
        let seq = log(&app)
            .append(
                &mut tx,
                NewAuditEntry {
                    actor: ActorRef {
                        namespace: None,
                        kind: ActorKind::System,
                        user: None,
                        name: None,
                        token: None,
                        token_name: None,
                    },
                    source: Source::Cli,
                    target: Some(AuditTargetDraft {
                        kind: TargetKind::Folder,
                        id: None,
                        label: "images/archive".to_owned(),
                    }),
                    ..entry.clone()
                },
            )
            .await
            .expect("appended");
        tx.commit().await.expect("committed");
        log(&app).get(seq).await.expect("the entry")
    };

    assert_eq!(seq, 11);
    assert_eq!(
        (
            read.seq,
            read.at,
            read.actor.clone(),
            read.source,
            read.code,
            read.action.as_str()
        ),
        (
            11,
            entry.at,
            entry.actor.clone(),
            Source::Mcp,
            AuditCode::TrashEmptied,
            "EmptyTrash"
        )
    );
    assert_eq!(
        (read.target, read.site, read.site_group),
        (None, None, None)
    );
    // The details read back with sorted keys, the same from both databases.
    assert_eq!(
        serde_json::to_string(&read.details).expect("serializes"),
        r#"{"count":1,"items":[{"kind":"leaf","label":"Old promo"}]}"#
    );
    assert_eq!(system.seq, 12);
    assert_eq!(
        serde_json::to_value(&system.actor).expect("serializes"),
        json!({ "kind": "system" })
    );
    let target = system.target.expect("a folder target");
    assert_eq!(
        (target.kind, target.id, target.label.as_str(), target.state),
        (
            TargetKind::Folder,
            None,
            "images/archive",
            TargetState::Exists
        )
    );
    assert_eq!(
        log(&app)
            .list(AuditList::default())
            .await
            .expect("a page")
            .total,
        12
    );
}

#[laravel::test]
async fn details_that_are_not_an_object_are_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut tx = app.storage().begin().await.expect("a transaction");

    let error = log(&app)
        .append(
            &mut tx,
            NewAuditEntry {
                details: json!([1, 2]),
                ..numbered("2026-12-01T12:00:00Z", 1)
            },
        )
        .await
        .expect_err("refused");

    assert_eq!(error.kind, ErrorKind::Internal);
}

#[laravel::test]
async fn a_leaf_target_reads_trashed_in_the_trash_and_gone_once_purged() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let spring = AuditList {
        leaf: Some(leaf("leaf.spring")),
        ..AuditList::default()
    };
    let states = async |app: &TestApp| -> Vec<(u64, TargetState)> {
        list(app, spring.clone())
            .await
            .into_iter()
            .map(|entry| (entry.seq, entry.target.expect("a target").state))
            .collect()
    };
    let before = states(&app).await;

    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(leaf("leaf.spring"), paula_stamp())
        .await
        .expect("trashed");
    tx.commit().await.expect("committed");
    let trashed = states(&app).await;
    let by_seq = log(&app).get(9).await.expect("entry 9");
    let services = list(
        &app,
        AuditList {
            leaf: Some(leaf("leaf.services")),
            ..AuditList::default()
        },
    )
    .await;

    let mut tx = storage.begin().await.expect("a transaction");
    tx.purge(leaf("leaf.spring")).await.expect("purged");
    tx.commit().await.expect("committed");
    let gone = states(&app).await;

    assert_eq!(before, [(9, TargetState::Exists)]);
    assert_eq!(trashed, [(9, TargetState::Trashed)]);
    assert_eq!(
        by_seq.target.map(|target| target.state),
        Some(TargetState::Trashed)
    );
    assert!(
        services
            .iter()
            .all(|entry| entry.target.as_ref().map(|t| t.state) == Some(TargetState::Exists))
    );
    // The entry keeps its label after the purge.
    assert_eq!(gone, [(9, TargetState::Gone)]);
    assert_eq!(
        log(&app)
            .get(9)
            .await
            .expect("entry 9")
            .target
            .map(|target| target.label),
        Some("Spring campaign".to_owned())
    );
}

#[laravel::test]
async fn a_token_target_reads_exists_while_the_token_is_stored_and_gone_after() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let agent = fixture_id("token.contentAgent");

    let stored = log(&app).get(6).await.expect("entry 6");
    // The token's row goes, as `RevokeToken` removes it.
    app.database()
        .query(
            "DELETE FROM oxleaf_tokens WHERE id = $1",
            &[json!(agent.to_string())],
        )
        .await;
    let revoked = log(&app).get(6).await.expect("entry 6");

    let target = |entry: AuditEntry| {
        let target = entry.target.expect("a token target");
        (target.kind, target.id, target.label, target.state)
    };
    assert_eq!(
        target(stored),
        (
            TargetKind::Token,
            Some(agent),
            "Content agent".to_owned(),
            TargetState::Exists
        )
    );
    assert_eq!(
        target(revoked),
        (
            TargetKind::Token,
            Some(agent),
            "Content agent".to_owned(),
            TargetState::Gone
        )
    );
}

/// A storage write, a revision and an audit entry in one `Tx` that is dropped without a commit
/// leave nothing.
#[laravel::test]
async fn a_storage_write_a_revision_and_an_audit_entry_in_one_dropped_transaction_leave_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let contact = leaf("leaf.contact");
    let head_before = storage
        .head(contact, "demo-en")
        .await
        .expect("head")
        .expect("a head");
    let draft = storage
        .load(contact, "demo-en", Variant::Draft)
        .await
        .expect("load")
        .expect("a draft")
        .document;
    let mut changed = draft.clone();
    changed
        .fields
        .insert("title".to_owned(), json!("Never committed"));

    let mut tx = storage.begin().await.expect("a transaction");
    tx.write_draft(
        contact,
        "demo-en",
        DraftWrite {
            expected: head_before.version,
            document: changed,
            stamp: paula_stamp(),
        },
    )
    .await
    .expect("written");
    let number = tx
        .append_revision(
            contact,
            "demo-en",
            NewRevision {
                id: RevisionId::new(),
                event: "updated".to_owned(),
                from: DocKind::Draft,
                details: Some(json!({})),
                autosave_run: None,
                stamp: paula_stamp(),
            },
        )
        .await
        .expect("appended");
    let seq = log(&app)
        .append(&mut tx, numbered("2026-12-01T12:00:00Z", 1))
        .await
        .expect("appended");
    drop(tx);

    // The writes were made inside the transaction ...
    assert_eq!((number, seq), (head_before.last_revision + 1, 11));
    // ... and none of them is left.
    let head_after = storage
        .head(contact, "demo-en")
        .await
        .expect("head")
        .expect("a head");
    assert_eq!(
        (
            head_after.version,
            head_after.last_revision,
            head_after.title.as_str()
        ),
        (head_before.version, head_before.last_revision, "Contact")
    );
    assert_eq!(
        log(&app)
            .list(AuditList::default())
            .await
            .expect("a page")
            .total,
        10
    );
    assert_eq!(
        log(&app).get(11).await.expect_err("no entry 11").kind,
        ErrorKind::NotFound
    );
}

/// 60 entries with the same time keep their insertion order, written one per transaction, five per
/// transaction and twenty in one transaction.
#[laravel::test]
async fn sixty_entries_with_the_same_time_keep_their_insertion_order() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let now = "2026-12-01T12:00:00Z";
    let mut n = 0;
    let mut seqs = Vec::new();
    // Twenty transactions of one entry, four of five, one of twenty.
    for size in std::iter::repeat_n(1, 20)
        .chain(std::iter::repeat_n(5, 4))
        .chain([20])
    {
        let mut tx = storage.begin().await.expect("a transaction");
        for _ in 0..size {
            n += 1;
            seqs.push(
                log(&app)
                    .append(&mut tx, numbered(now, n))
                    .await
                    .expect("appended"),
            );
        }
        tx.commit().await.expect("committed");
    }

    let first = log(&app).list(AuditList::default()).await.expect("page 1");
    let second = log(&app)
        .list(AuditList {
            page: Some(2),
            ..AuditList::default()
        })
        .await
        .expect("page 2");

    assert_eq!(n, 60);
    assert_eq!(seqs, (11..=70).collect::<Vec<u64>>());
    assert_eq!(
        (first.total, first.items.len(), second.items.len()),
        (70, 50, 20)
    );
    let order: Vec<(u64, Value)> = first
        .items
        .iter()
        .chain(&second.items)
        .map(|entry| {
            (
                entry.seq,
                entry.details.get("n").cloned().unwrap_or(Value::Null),
            )
        })
        .collect();
    let mut expected: Vec<(u64, Value)> = (1..=60_u32)
        .rev()
        .map(|n| (u64::from(n) + 10, json!(n)))
        .collect();
    expected.extend((1..=10).rev().map(|seq| (seq, Value::Null)));
    assert_eq!(order, expected);
    // The last item of page 2 is the oldest fixture entry.
    assert_eq!(
        second.items.last().map(|entry| entry.at),
        Some(at("2026-11-20T09:00:00Z"))
    );
}

/// `audit_list` as `name` with a JSON input, through the read registry.
async fn read_list(app: &TestApp, name: &str, input: Value) -> Value {
    app.as_user(name)
        .read_json("audit_list", input)
        .await
        .expect("audit_list")
}

/// The `code` of every item of a page.
fn item_codes(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["code"].as_str().expect("a code").to_owned())
        .collect()
}

#[laravel::test]
async fn ac_audlog_01_audit_list_returns_the_ten_fixture_entries_newest_first() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let page = read_list(&app, "ada", json!({})).await;

    assert_eq!(page["total"], 10);
    let items = page["items"].as_array().expect("items");
    assert_eq!(items.len(), 10);
    let first = &items[0];
    assert_eq!(first["code"], "user_invited");
    assert_eq!(first["at"], "2026-11-30T16:00:00Z");
    assert_eq!(first["actor"]["name"], "Ada Admin");
    assert_eq!(first["source"], "cli");
    assert_eq!(first["target"]["kind"], "user");
    assert_eq!(first["target"]["label"], "Ivy Invited");
    let last = &items[9];
    assert_eq!(last["code"], "created");
    assert_eq!(last["at"], "2026-11-20T09:00:00Z");
    assert_eq!(last["target"]["label"], "Services");
    assert_eq!(last["site"], "demo-en");
}

#[laravel::test]
async fn ac_audlog_02_actor_type_agent_returns_the_one_token_entry() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let page = read_list(&app, "ada", json!({ "actor_type": "agent" })).await;

    assert_eq!(page["total"], 1);
    let items = page["items"].as_array().expect("items");
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(item["actor"]["kind"], "token");
    assert_eq!(item["actor"]["name"], "Paula Publisher");
    assert_eq!(item["actor"]["token_name"], "Content agent");
    assert_eq!(item["source"], "mcp");
    assert_eq!(item["code"], "updated");
    assert_eq!(item["target"]["label"], "Hello Oxleaf");
    assert_eq!(item["site"], "demo-en");
}

#[laravel::test]
async fn ac_audlog_03_the_actor_filter_tells_a_user_from_their_token() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let paula = app.id("user.paula").to_string();
    let agent = app.id("token.contentAgent").to_string();

    let by_paula = read_list(&app, "ada", json!({ "actor": paula })).await;
    let by_agent = read_list(&app, "ada", json!({ "actor": agent })).await;

    assert_eq!(by_paula["total"], 4);
    assert_eq!(
        item_codes(&by_paula),
        [
            "scheduled_publish",
            "token_created",
            "published",
            "published"
        ]
    );
    assert_eq!(by_agent["total"], 1);
    let items = by_agent["items"].as_array().expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["actor"]["kind"], "token");
    assert_eq!(items[0]["actor"]["token"], agent);
}

#[laravel::test]
async fn ac_audlog_04_the_action_site_and_leaf_filters() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let services = fixture_id("leaf.services").to_string();

    let published = read_list(&app, "ada", json!({ "action": "published" })).await;
    let on_site = read_list(&app, "ada", json!({ "site": "demo-en" })).await;
    let on_leaf = read_list(&app, "ada", json!({ "leaf": services })).await;

    assert_eq!(published["total"], 2);
    assert_eq!(item_codes(&published), ["published", "published"]);
    assert_eq!(on_site["total"], 7);
    assert_eq!(item_codes(&on_site).len(), 7);
    assert_eq!(on_leaf["total"], 3);
    assert_eq!(item_codes(&on_leaf), ["updated", "published", "created"]);
}

#[laravel::test]
async fn ac_audlog_05_from_is_inclusive_and_to_exclusive() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let narrow = read_list(
        &app,
        "ada",
        json!({ "from": "2026-11-27T07:15:00Z", "to": "2026-11-28T14:00:00Z" }),
    )
    .await;
    let wide = read_list(
        &app,
        "ada",
        json!({ "from": "2026-11-26T23:00:00Z", "to": "2026-11-28T23:00:00Z" }),
    )
    .await;

    let times = |page: &Value| -> Vec<String> {
        page["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item["at"].as_str().expect("a time").to_owned())
            .collect()
    };
    assert_eq!(narrow["total"], 1);
    assert_eq!(times(&narrow), ["2026-11-27T07:15:00Z"]);
    assert_eq!(wide["total"], 2);
    assert_eq!(
        times(&wide),
        ["2026-11-28T14:00:00Z", "2026-11-27T07:15:00Z"]
    );
}

#[laravel::test]
async fn ac_audlog_07_a_user_without_audit_view_reads_neither_the_list_nor_an_entry() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let newest = log(&app)
        .list(AuditList::default())
        .await
        .expect("a page")
        .items[0]
        .seq;
    let paula = app.as_user("paula");

    let list = paula
        .read_json("audit_list", json!({}))
        .await
        .expect_err("denied");
    let get = paula
        .read_json("audit_get", json!({ "seq": newest }))
        .await
        .expect_err("denied");

    for error in [list, get] {
        assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
        assert_eq!(error.to_json()["error"]["permission"], "audit.view");
    }
}

#[laravel::test]
async fn ac_audlog_14_audit_get_returns_one_entry_with_its_details() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");
    let found = read_list(
        &app,
        "ada",
        json!({ "from": "2026-11-28T14:00:00Z", "to": "2026-11-28T14:00:01Z" }),
    )
    .await;
    let seq = found["items"][0]["seq"].clone();
    assert!(
        seq.is_u64(),
        "the fixture entry of 2026-11-28T14:00:00Z: {found}"
    );

    let entry = ada
        .read_json("audit_get", json!({ "seq": seq }))
        .await
        .expect("audit_get");

    assert_eq!(entry["seq"], seq);
    assert_eq!(entry["at"], "2026-11-28T14:00:00Z");
    assert_eq!(entry["code"], "updated");
    assert_eq!(entry["actor"]["name"], "Eddie Editor");
    assert_eq!(entry["target"]["kind"], "leaf");
    assert_eq!(
        entry["target"]["id"],
        fixture_id("leaf.services").to_string()
    );
    assert_eq!(entry["details"]["changed_fields"], json!(["blocks"]));
    assert_eq!(entry["details"]["revision"], 3);
    assert_eq!(entry["details"]["previous_revision"], 2);
}

#[laravel::test]
async fn ac_audlog_16_an_unknown_code_or_site_is_invalid_input() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");

    let code = ada
        .read_json("audit_list", json!({ "action": "no_such_code" }))
        .await
        .expect_err("an unknown code");
    let site = ada
        .read_json("audit_list", json!({ "site": "no-such-site" }))
        .await
        .expect_err("an unknown site");

    assert_eq!(code.kind, ErrorKind::InvalidInput, "{code}");
    assert_eq!(issue_pointer(&code).as_deref(), Some("/action"));
    assert_eq!(site.kind, ErrorKind::InvalidInput, "{site}");
    assert_eq!(issue_pointer(&site).as_deref(), Some("/site"));
}

#[laravel::test]
async fn ac_audlog_19_audit_get_of_an_unknown_number_is_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .read_json("audit_get", json!({ "seq": 999 }))
        .await
        .expect_err("no entry 999");

    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
}

#[laravel::test]
async fn the_audit_reads_are_listed_with_their_meta_and_page_past_the_end_is_empty() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let reads = app.resolve::<oxleaf::action::ReadRegistry>();

    for name in ["audit_get", "audit_list"] {
        let entry = reads.get(name).expect("registered");
        assert!(
            entry.meta.cli && !entry.meta.mcp && !entry.meta.user_only,
            "{name}"
        );
        assert_eq!(
            entry.meta.needs,
            [oxleaf::action::Permission::Capability(
                oxleaf::auth::Capability::AuditView
            )]
        );
    }
    let list = &reads.get("audit_list").expect("registered").input_schema;
    assert_eq!(list["required"], json!([]));
    assert_eq!(list["properties"]["page"]["minimum"], 1);
    assert_eq!(list["properties"]["actor"]["format"], "uuid");
    assert_eq!(list["properties"]["from"]["format"], "date-time");
    let get = &reads.get("audit_get").expect("registered").input_schema;
    assert_eq!(get["required"], json!(["seq"]));

    let empty = read_list(&app, "ada", json!({ "page": 2 })).await;
    assert_eq!(empty["items"], json!([]));
    assert_eq!(empty["total"], 10);
    assert_eq!(
        (empty["page"].clone(), empty["per_page"].clone()),
        (json!(2), json!(50))
    );
    let page_zero = app
        .as_user("ada")
        .read_json("audit_list", json!({ "page": 0 }))
        .await
        .expect_err("page 0");
    assert_eq!(issue_pointer(&page_zero).as_deref(), Some("/page"));
    let null = app
        .as_user("ada")
        .read_json("audit_list", json!({ "site": null }))
        .await
        .expect_err("null is not a site");
    assert_eq!(issue_pointer(&null).as_deref(), Some("/site"));
}

#[laravel::test]
async fn ac_audlog_15_an_entry_keeps_the_actor_name_it_was_written_with() {
    let app = TestApp::fixture(Fixture::Ux).await;

    app.as_user("ada")
        .dispatch(oxleaf::auth::UpdateAccount {
            name: Some("Ada Lovelace".to_owned()),
            ..oxleaf::auth::UpdateAccount::default()
        })
        .await
        .expect("ada renames herself");
    let page = read_list(&app, "ada", json!({})).await;

    assert_eq!(page["total"], 11);
    let items = page["items"].as_array().expect("items");
    assert_eq!(items[0]["code"], "user_updated");
    assert_eq!(items[0]["action"], "UpdateAccount");
    assert_eq!(items[0]["actor"]["name"], "Ada Lovelace");
    assert_eq!(
        items[0]["actor"]["user"],
        json!(fixture_id("user.ada").to_string())
    );
    assert_eq!(items[0]["target"]["label"], "Ada Lovelace");
    let invited = items
        .iter()
        .find(|item| item["at"] == "2026-11-30T16:00:00Z")
        .expect("the fixture entry of 2026-11-30T16:00:00Z");
    assert_eq!(invited["code"], "user_invited");
    assert_eq!(invited["actor"]["name"], "Ada Admin");
}

#[laravel::test]
async fn ac_audlog_10_sign_in_reads_presence_ui_state_and_sign_out_write_no_entry() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let input = oxleaf::auth::SignIn {
        email: "ada@oxleaf.test".to_owned(),
        password: oxleaf::testing::FIXTURE_PASSWORD.into(),
    };

    let started = app
        .scope(async move || oxleaf::auth::sign_in(input).await)
        .await
        .expect("ada signs in");
    let about = json!({ "leaf": fixture_id("leaf.about").to_string(), "site": "demo-en" });
    let ada = app.with_session(&started);
    ada.read_json("leaf_get", about.clone())
        .await
        .expect("ada reads about");
    ada.read_json("presence_poll", about)
        .await
        .expect("ada polls the presence on about");
    let current = oxleaf::auth::CurrentUser {
        user: started.user,
        session: started.session,
    };
    app.scope(async move || {
        oxleaf::auth::ui_state_set(
            &current,
            oxleaf::auth::UiStateSet {
                sidebar_collapsed: Some(true),
                ..oxleaf::auth::UiStateSet::default()
            },
        )
        .await
    })
    .await
    .expect("ada collapses the sidebar");
    let session = started.session;
    app.scope(async move || oxleaf::auth::sign_out(session).await)
        .await
        .expect("ada signs out");

    // Each step happened: the poll and the UI state are stored, the session is gone.
    assert_eq!(app.database().count("oxleaf_presence").await, 1);
    let collapsed = app
        .database()
        .query(
            "SELECT CASE WHEN sidebar_collapsed THEN 1 ELSE 0 END AS collapsed              FROM oxleaf_ui_state WHERE user_id = $1",
            &[json!(fixture_id("user.ada").to_string())],
        )
        .await;
    assert_eq!(collapsed.len(), 1, "{collapsed:?}");
    assert_eq!(collapsed[0]["collapsed"], 1, "{collapsed:?}");
    assert_eq!(app.database().count("oxleaf_sessions").await, 0);
    let page = read_list(&app, "ada", json!({})).await;
    assert_eq!(page["total"], 10, "{page:#}");
}

/// `ada` saves `fields` on `leaf.contact` (`demo-en`) at the current version: the version
/// `leaf_get` returns to her.
async fn ada_saves_contact(app: &TestApp, fields: Value) {
    let detail = app
        .as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": fixture_id("leaf.contact"), "site": "demo-en" }),
        )
        .await
        .expect("ada reads contact");
    app.as_user("ada")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": fixture_id("leaf.contact"),
                "site": "demo-en",
                "base_version": detail["version"],
                "fields": fields,
            }),
        )
        .await
        .expect("ada saves contact");
}

#[laravel::test]
async fn ac_audlog_06_saves_at_one_time_keep_their_order_across_pages() {
    let app = TestApp::fixture(Fixture::Ux).await;
    for n in 1..=45 {
        ada_saves_contact(&app, json!({ "title": format!("Contact {n:02}") })).await;
    }

    let first = read_list(&app, "ada", json!({ "page": 1 })).await;
    let second = read_list(&app, "ada", json!({ "page": 2 })).await;

    assert_eq!(first["total"], 55);
    assert_eq!(second["total"], 55);
    let first_items = first["items"].as_array().expect("items");
    let second_items = second["items"].as_array().expect("items");
    assert_eq!(first_items.len(), 50);
    assert_eq!(second_items.len(), 5);
    // Every save carries the app clock's one time; the last one is first.
    assert_eq!(first_items[0]["at"], oxleaf::testing::FIXTURE_NOW);
    assert_eq!(first_items[44]["at"], oxleaf::testing::FIXTURE_NOW);
    assert_eq!(
        first_items[0]["details"]["revision"], 46,
        "{:#}",
        first_items[0]
    );
    let last = second_items.last().expect("an item");
    assert_eq!(last["at"], "2026-11-20T09:00:00Z", "{last:#}");
    assert_eq!(last["code"], "created");
    assert_eq!(last["target"]["label"], "Services");
}

#[laravel::test]
async fn ac_audlog_08_a_save_is_audited_with_its_target_site_group_and_revisions() {
    let app = TestApp::fixture(Fixture::Ux).await;

    ada_saves_contact(&app, json!({ "title": "Contact us" })).await;

    let page = read_list(&app, "ada", json!({})).await;
    assert_eq!(page["total"], 11);
    let entry = &page["items"][0];
    assert_eq!(entry["code"], "updated", "{entry:#}");
    assert_eq!(entry["action"], "UpdateLeaf");
    assert_eq!(entry["actor"]["kind"], "user");
    assert_eq!(entry["actor"]["user"], fixture_id("user.ada").to_string());
    assert_eq!(entry["source"], "admin");
    assert_eq!(entry["at"], oxleaf::testing::FIXTURE_NOW);
    assert_eq!(
        entry["target"],
        json!({
            "kind": "leaf",
            "id": fixture_id("leaf.contact").to_string(),
            "label": "Contact us",
            "state": "exists"
        })
    );
    assert_eq!(entry["site"], "demo-en");
    assert_eq!(entry["site_group"], "demo");
    assert_eq!(entry["details"]["changed_fields"], json!(["title"]));
    assert_eq!(entry["details"]["revision"], 2);
    assert_eq!(entry["details"]["previous_revision"], 1);
}

#[laravel::test]
async fn ac_audlog_11_a_save_through_the_cli_is_audited_with_the_source_cli() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = crate::cli::current_version(&app, "ada", "leaf.contact", "demo-en").await;
    let args = crate::cli::leaf_update_args(
        &app,
        Some("ada@oxleaf.test"),
        "leaf.contact",
        "demo-en",
        v,
        r#"{"title":"Via CLI"}"#,
    );

    let output = crate::cli::starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let entries = list(&app, AuditList::default()).await;
    let newest = &entries[0];
    assert_eq!(newest.code, AuditCode::Updated);
    assert_eq!(newest.actor.kind, ActorKind::User);
    assert_eq!(newest.actor.user, Some(user("user.ada")));
    assert_eq!(newest.source, Source::Cli);
}

#[laravel::test]
async fn ac_audlog_12_a_save_over_mcp_is_audited_with_the_token_and_its_owner() {
    use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;

    let app = TestApp::fixture(Fixture::Ux).await;
    let v =
        crate::mcp::agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;

    let response = crate::mcp::call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_update",
        crate::mcp::update_arguments(
            &app,
            "leaf.helloOxleaf",
            "demo-en",
            v,
            json!({ "summary": "Agent edit" }),
        ),
    )
    .await;

    assert_eq!(
        crate::mcp::result(&response)["isError"],
        false,
        "{:#}",
        response.message
    );
    let entries = list(&app, AuditList::default()).await;
    let newest = &entries[0];
    assert_eq!(newest.code, AuditCode::Updated);
    assert_eq!(newest.source, Source::Mcp);
    assert_eq!(newest.actor.kind, ActorKind::Token);
    assert_eq!(newest.actor.name.as_deref(), Some("Paula Publisher"));
    assert_eq!(newest.actor.token_name.as_deref(), Some("Content agent"));
}

/// `audit_list` as `reader` with `input`.
#[allow(
    clippy::result_large_err,
    reason = "the error of a read, as the registry returns it"
)]
async fn audit_list_as(app: &TestApp, reader: &str, input: Value) -> Result<Value, Error> {
    app.as_user(reader).read_json("audit_list", input).await
}

/// `mia` files the report "Q4" in a `MiniNoteExt` app and returns its identifier.
async fn file_q4(app: &TestApp) -> String {
    app.as_user("mia")
        .dispatch(crate::schemas::mini_note_ext::FileReport {
            title: "Q4".to_owned(),
        })
        .await
        .expect("mia holds gate.reports.manage")
        .report
}

#[laravel::test]
async fn ac_audlog_20_an_extension_action_writes_its_code_and_target_kind() {
    let app = crate::schemas::mini_note_ext::build().await;

    let report = file_q4(&app).await;
    let page = audit_list_as(&app, "mia", json!({}))
        .await
        .expect("mia holds audit.view");

    let newest = &page["items"][0];
    assert_eq!(newest["code"], "gate.report_filed", "{newest:#}");
    assert_eq!(newest["action"], "FileReport");
    assert_eq!(newest["actor"]["kind"], "user");
    assert_eq!(
        newest["actor"]["user"],
        json!(fixture_id("user.mia").hyphenated().to_string())
    );
    assert_eq!(
        newest["target"],
        json!({ "kind": "gate.report", "id": report, "label": "Q4", "state": "exists" })
    );
    assert_eq!(newest["site"], Value::Null);
    assert_eq!(newest["site_group"], Value::Null);
}

#[laravel::test]
async fn ac_audlog_21_the_action_filter_knows_the_registered_extension_codes() {
    let app = crate::schemas::mini_note_ext::build().await;
    file_q4(&app).await;

    let filed = audit_list_as(&app, "mia", json!({ "action": "gate.report_filed" }))
        .await
        .expect("a registered code");
    let nope = audit_list_as(&app, "mia", json!({ "action": "gate.nope" }))
        .await
        .expect_err("no extension declares gate.nope");

    assert_eq!(filed["total"], 1, "{filed:#}");
    assert_eq!(filed["items"][0]["code"], "gate.report_filed");
    assert_eq!(nope.kind, ErrorKind::InvalidInput, "{nope}");
}

#[laravel::test]
async fn ac_audlog_22_audit_codes_and_target_kinds_carry_the_namespace_once() {
    use crate::schemas::mini_note_ext::{
        self, GATE_AUDIT_CODE_WITHOUT_NAMESPACE, GATE_TARGET_KIND_TWICE,
        GATE_TARGET_KIND_UPPER_CASE, GateWith,
    };

    let failure = async |configure: fn(&mut oxleaf::Oxleaf)| {
        mini_note_ext::builder_with(configure)
            .try_build()
            .await
            .err()
            .expect("the app does not boot")
            .message
    };

    let code = failure(|ox| {
        mini_note_ext::configure_with::<GateWith<GATE_AUDIT_CODE_WITHOUT_NAMESPACE>>(
            ox,
            mini_note_ext::roles(),
        );
    })
    .await;
    assert!(
        code.contains("audit code report_filed of extension gate is invalid"),
        "{code}"
    );

    let twice = failure(|ox| {
        mini_note_ext::configure_with::<GateWith<GATE_TARGET_KIND_TWICE>>(
            ox,
            mini_note_ext::roles(),
        );
    })
    .await;
    assert!(
        twice.contains("duplicate target kind: gate.report"),
        "{twice}"
    );

    let upper = failure(|ox| {
        mini_note_ext::configure_with::<GateWith<GATE_TARGET_KIND_UPPER_CASE>>(
            ox,
            mini_note_ext::roles(),
        );
    })
    .await;
    assert!(
        upper.contains("target kind gate.Report of extension gate is invalid"),
        "{upper}"
    );
}

#[laravel::test]
async fn ac_audlog_23_entries_of_a_removed_extension_read_back_with_their_keys() {
    let app = crate::schemas::mini_note_ext::build().await;
    file_q4(&app).await;
    let store = app.store();

    let rebuilt = TestApp::builder()
        .configure(crate::schemas::mini_note::configure)
        .reuse(&store)
        .build()
        .await;
    let page = audit_list_as(&rebuilt, "mia", json!({}))
        .await
        .expect("mia still holds audit.view");
    let filtered = audit_list_as(&rebuilt, "mia", json!({ "action": "gate.report_filed" }))
        .await
        .expect_err("no registered extension declares the code any more");

    let newest = &page["items"][0];
    assert_eq!(newest["code"], "gate.report_filed", "{newest:#}");
    assert_eq!(newest["target"]["kind"], "gate.report");
    assert_eq!(newest["target"]["state"], "exists");
    assert_eq!(filtered.kind, ErrorKind::InvalidInput, "{filtered}");
    // The typed read gives the stored keys back as well.
    let entry = log(&rebuilt)
        .list(AuditList::default())
        .await
        .expect("a page")
        .items
        .remove(0);
    assert_eq!(entry.code.as_str(), "gate.report_filed");
    assert!(!entry.code.is_core());
    let target = entry.target.expect("a target");
    assert_eq!(target.kind, TargetKind::extension("gate.report"));
    assert_eq!(target.state, TargetState::Exists);
}

#[laravel::test]
async fn ac_audlog_24_an_extensions_own_actor_is_audited_and_matches_no_actor_type() {
    use crate::schemas::mini_note_ext::{FileReport, Gate};
    let app = crate::schemas::mini_note_ext::build().await;

    app.as_principal(oxleaf::action::Principal::extension::<Gate>())
        .dispatch(FileReport {
            title: "Auto".to_owned(),
        })
        .await
        .expect("the extension's own principal files a report");
    let all = audit_list_as(&app, "mia", json!({}))
        .await
        .expect("mia holds audit.view");
    let people = audit_list_as(&app, "mia", json!({ "actor_type": "person" }))
        .await
        .expect("a known actor type");
    let agents = audit_list_as(&app, "mia", json!({ "actor_type": "agent" }))
        .await
        .expect("a known actor type");

    let newest = &all["items"][0];
    assert_eq!(newest["code"], "gate.report_filed", "{newest:#}");
    assert_eq!(newest["source"], "extension", "{newest:#}");
    assert_eq!(
        newest["actor"],
        json!({ "kind": "extension", "namespace": "gate" })
    );
    let seq = newest["seq"].clone();
    for filtered in [&people, &agents] {
        let items = filtered["items"].as_array().expect("items");
        assert!(
            items
                .iter()
                .all(|item| item["seq"] != seq && item["actor"]["kind"] != "extension"),
            "{filtered:#}"
        );
    }
    let row = app
        .database()
        .audit_row(seq.as_u64().expect("a sequence number"))
        .await
        .expect("the entry's stored row");
    assert_eq!(row["code"], "gate.report_filed", "{row:?}");
    assert_eq!(row["actor_kind"], "extension", "{row:?}");
    assert_eq!(row["actor_name"], "gate", "{row:?}");
    assert_eq!(row["actor_user_id"], Value::Null, "{row:?}");
    assert_eq!(row["actor_token_id"], Value::Null, "{row:?}");
}

#[laravel::test]
async fn ac_audlog_09_a_denied_an_invalid_and_a_stale_dispatch_are_not_audited() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let denied = crate::publish::publish_now(&app, "eddie", "leaf.services", "demo-en")
        .await
        .expect_err("eddie has no publish");
    let invalid = crate::publish::publish_now(&app, "paula", "leaf.releaseNotes", "demo-en")
        .await
        .expect_err("category is empty");
    let current = crate::publish::version(&app, "leaf.contact", "demo-en").await;
    let stale = app
        .as_user("paula")
        .dispatch(crate::publish::update(
            "leaf.contact",
            "demo-en",
            oxleaf::storage::Version::new(current.get() + 5).expect("at least 1"),
            json!({ "title": "X" }),
        ))
        .await
        .expect_err("the version is stale");

    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    assert_eq!(invalid.kind, ErrorKind::ValidationFailed, "{invalid}");
    assert_eq!(stale.kind, ErrorKind::StaleVersion, "{stale}");
    assert_eq!(crate::publish::audit_count(&app).await, 10);
}

/// The codes and target states of the entries `ada` reads for a leaf of the UX fixture.
async fn of_leaf(app: &TestApp, name: &str) -> Vec<(String, String)> {
    let page = app
        .as_user("ada")
        .read_json("audit_list", json!({ "leaf": app.id(name).to_string() }))
        .await
        .expect("the audit log");
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|entry| {
            (
                entry["code"].as_str().expect("a code").to_owned(),
                entry["target"]["state"]
                    .as_str()
                    .expect("a state")
                    .to_owned(),
            )
        })
        .collect()
}

#[laravel::test]
async fn ac_audlog_13_a_leaf_target_reads_trashed_then_gone() {
    let app = TestApp::fixture(Fixture::Ux).await;
    crate::bin::delete_as(&app, "paula", "leaf.spring")
        .await
        .expect("deleted");

    let trashed = of_leaf(&app, "leaf.spring").await;
    app.as_user("ada")
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect("emptied");
    let gone = of_leaf(&app, "leaf.spring").await;

    let pair = |code: &str, state: &str| (code.to_owned(), state.to_owned());
    assert_eq!(
        trashed,
        [
            pair("trashed", "trashed"),
            pair("scheduled_publish", "trashed")
        ]
    );
    assert_eq!(
        gone,
        [pair("trashed", "gone"), pair("scheduled_publish", "gone")]
    );
}

#[laravel::test]
async fn ac_audlog_18_five_actions_write_five_entries_newest_first() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let paula = app.as_user("paula");
    let id = |name: &str| app.id(name).to_string();
    let version = crate::publish::version(&app, "leaf.services", "demo-en").await;

    paula
        .dispatch_json(
            "leaf_publish",
            json!({ "leaf": id("leaf.services"), "site": "demo-en", "base_version": version.get() }),
        )
        .await
        .expect("published");
    paula
        .dispatch_json(
            "leaf_reorder",
            json!({ "leaf": id("leaf.contact"), "position": "first" }),
        )
        .await
        .expect("reordered");
    paula
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.services"), "site": "demo-nl" }),
        )
        .await
        .expect("disabled");
    crate::bin::delete_as(&app, "paula", "leaf.spring")
        .await
        .expect("deleted");
    app.as_user("ada")
        .dispatch_json("token_revoke", json!({ "token": id("token.contentAgent") }))
        .await
        .expect("revoked");

    let page = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("the audit log");
    assert_eq!(page["total"], 15);
    let codes: Vec<&str> = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .take(5)
        .map(|entry| entry["code"].as_str().expect("a code"))
        .collect();
    assert_eq!(
        codes,
        [
            "token_revoked",
            "trashed",
            "disabled_on_site",
            "reordered",
            "published"
        ]
    );
}

#[laravel::test]
async fn actor_ref_names_a_stored_user_token_and_extension() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    let ada = app.id("user.ada");
    let token = app.id("token.contentAgent");

    let user = oxleaf::audit::actor_ref(&mut tx, "user", Some(ada))
        .await
        .expect("the user's names");
    let agent = oxleaf::audit::actor_ref(&mut tx, "token", Some(token))
        .await
        .expect("the token's names");
    let extension = oxleaf::audit::actor_ref(&mut tx, "extension", None)
        .await
        .expect("an extension");

    assert_eq!(user.kind, ActorKind::User);
    assert_eq!(user.name.as_deref(), Some("Ada Admin"));
    assert_eq!(agent.kind, ActorKind::Token);
    assert_eq!(agent.token_name.as_deref(), Some("Content agent"));
    assert!(agent.user.is_some() && agent.name.is_some(), "{agent:?}");
    assert_eq!(extension.kind, ActorKind::Extension);
    assert_eq!(extension.namespace, None);
}
