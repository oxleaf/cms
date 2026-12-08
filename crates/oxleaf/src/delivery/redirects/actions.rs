//! The actions `CreateRedirect`, `UpdateRedirect` and `DeleteRedirect`: manual redirects, and
//! deleting any redirect.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::lookup::answers;
use super::{
    MAX_PATH_CHARS, REDIRECT_MAX_HOPS, Redirect, RedirectOrigin, RedirectStatus, RedirectTarget,
    keys, normalize_from, path_part, store,
};
use crate::action::events::{RedirectCreated, RedirectDeleted, RedirectUpdated};
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, AuditTargetDraft, Error, EventMeta, Handle, Outcome,
    Permission,
};
use crate::audit::TargetKind;
use crate::auth::Capability;
use crate::delivery::{UrlPolicy, sanitize_url};
use crate::id::RedirectId;
use crate::schema::{FieldPath, Problem, SchemaDescription, Tier};
use crate::storage::{StorageRead as _, Tx};

/// What the redirect actions need to be listed.
const MANAGE: &[Permission] = &[Permission::Capability(Capability::RedirectsManage)];

/// The first segments a `from` path never starts with: the leaves under `/_data` are data, and
/// `/__oxleaf` is Oxleaf's own.
const RESERVED_SEGMENTS: [&str; 2] = ["_data", "__oxleaf"];

/// Creates a manual redirect from a path of a site to a leaf or a URL.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateRedirect {
    /// The site whose path is redirected.
    pub site: Handle,
    /// The path within the site, starting with `/`; one trailing slash is removed.
    pub from: String,
    /// `{ "leaf": "<id>" }` for a leaf of the site's group, or `{ "url": "<path or URL>" }` for a
    /// path within the site or an absolute http or https URL.
    pub to: RedirectTarget,
    /// 301 (the default) or 302.
    #[serde(rename = "type", default)]
    pub status: RedirectStatus,
}

/// Changes the path, the target or the type of a manual redirect; absent members stay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateRedirect {
    /// The redirect.
    pub redirect: RedirectId,
    /// The new path within the site, starting with `/`; one trailing slash is removed.
    #[serde(default)]
    pub from: Option<String>,
    /// The new target: `{ "leaf": "<id>" }` or `{ "url": "<path or URL>" }`.
    #[serde(default)]
    pub to: Option<RedirectTarget>,
    /// The new type: 301 or 302.
    #[serde(default, rename = "type")]
    pub status: Option<RedirectStatus>,
}

/// Deletes a redirect permanently, a manual or an automatic one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteRedirect {
    /// The redirect.
    pub redirect: RedirectId,
}

/// What `DeleteRedirect` returns: no members (`{}`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct DeletedRedirect {}

/// The redirect an action changes, as it is stored, and what `validate` decided for it.
struct Planned {
    stored: Redirect,
    from: String,
    to: RedirectTarget,
    status: RedirectStatus,
}

impl Action for CreateRedirect {
    type Output = Redirect;
    const META: ActionMeta = ActionMeta {
        name: "CreateRedirect",
        wire_name: "redirect_create",
        audit_code: "redirect_created",
        event: "RedirectCreated",
        title: "Create a redirect",
        description: "Redirects a path of a site that no page answers to a leaf or a URL, with \
                      the type 301 (the default) or 302. Needs the capability redirects.manage \
                      on the site.",
        needs: MANAGE,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        if cx.sites().site(&self.site).is_none() {
            return Err(Error::not_found("site", self.site.as_str()));
        }
        cx.access()
            .capability(
                cx.principal(),
                Capability::RedirectsManage,
                Some(&self.site),
            )
            .await
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let from = normalize_from(&self.from);
        let to = cleaned(&self.to);
        let check = Check {
            site: self.site.as_str(),
            raw_from: Some(&self.from),
            from: &from,
            to: Some(&to),
            own: None,
        };
        let shared = cx.tx().shared();
        let problems = check.problems(cx.tx(), &shared.schema).await?;
        if !problems.is_empty() {
            return Err(Error::validation_failed(problems));
        }
        cx.carry((from, to));
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<Redirect>, Error> {
        let (from, to) = cx
            .carried::<(String, RedirectTarget)>()
            .ok_or_else(Error::internal)?;
        let now = crate::clock::truncate_to_millis(cx.now());
        let redirect = Redirect {
            id: RedirectId::new(),
            site: self.site.into_string(),
            from,
            to,
            status: self.status,
            origin: RedirectOrigin::Manual,
            created_at: now,
            updated_at: now,
        };
        cx.tx()
            .scope(async |tx| store::insert(&tx.framework(), &redirect).await)
            .await?;
        let event = RedirectCreated {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            redirect: redirect.id,
            site: redirect.site.clone(),
            from: redirect.from.clone(),
            origin: redirect.origin,
        };
        let audit = redirect_audit(
            &redirect,
            json!({
                "from": redirect.from,
                "to": redirect.to.json(),
                "type": redirect.status.code(),
            }),
        );
        Ok(Outcome::changed(redirect, audit, vec![Box::new(event)]))
    }
}

impl Action for UpdateRedirect {
    type Output = Redirect;
    const META: ActionMeta = ActionMeta {
        name: "UpdateRedirect",
        wire_name: "redirect_update",
        audit_code: "redirect_updated",
        event: "RedirectUpdated",
        title: "Update a redirect",
        description: "Changes the path, the target or the type of a manual redirect; members left \
                      out stay. An automatic redirect cannot be changed, only deleted. Needs the \
                      capability redirects.manage on the redirect's site.",
        needs: MANAGE,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let stored = stored_and_authorized(cx, self.redirect).await?;
        cx.carry(stored);
        Ok(())
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let stored = cx.carried::<Redirect>().ok_or_else(Error::internal)?;
        if stored.origin == RedirectOrigin::Automatic {
            return Err(Error::conflict(
                "automatic_redirect",
                json!({}),
                "An automatic redirect cannot be changed; delete it instead.",
            ));
        }
        let from = self
            .from
            .as_deref()
            .map_or_else(|| stored.from.clone(), normalize_from);
        let given_to = self.to.as_ref().map(cleaned);
        let to = given_to.clone().unwrap_or_else(|| stored.to.clone());
        let site = stored.site.clone();
        let check = Check {
            site: &site,
            raw_from: self.from.as_deref(),
            from: &from,
            to: given_to.as_ref(),
            own: Some(stored.id),
        };
        let shared = cx.tx().shared();
        let mut problems = check.problems(cx.tx(), &shared.schema).await?;
        // A new path can close a loop with the stored target too.
        if self.from.is_some()
            && given_to.is_none()
            && let Some(problem) = check.self_problem(cx.tx(), &to).await?
        {
            problems.push(problem);
        }
        if !problems.is_empty() {
            return Err(Error::validation_failed(problems));
        }
        let status = self.status.unwrap_or(stored.status);
        cx.carry(Planned {
            stored,
            from,
            to,
            status,
        });
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<Redirect>, Error> {
        let Planned {
            stored,
            from,
            to,
            status,
        } = cx.carried::<Planned>().ok_or_else(Error::internal)?;
        let mut changed: Vec<&str> = Vec::new();
        if from != stored.from {
            changed.push("from");
        }
        if to != stored.to {
            changed.push("to");
        }
        if status != stored.status {
            changed.push("type");
        }
        if changed.is_empty() {
            return Ok(Outcome::unchanged(stored));
        }
        let now = crate::clock::truncate_to_millis(cx.now());
        let redirect = Redirect {
            from,
            to,
            status,
            updated_at: now,
            ..stored
        };
        cx.tx()
            .scope(async |tx| store::update(&tx.framework(), &redirect).await)
            .await?;
        let event = RedirectUpdated {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            redirect: redirect.id,
            site: redirect.site.clone(),
            from: redirect.from.clone(),
            origin: redirect.origin,
        };
        let audit = redirect_audit(&redirect, json!({ "changed": changed }));
        Ok(Outcome::changed(redirect, audit, vec![Box::new(event)]))
    }
}

impl Action for DeleteRedirect {
    type Output = DeletedRedirect;
    const META: ActionMeta = ActionMeta {
        name: "DeleteRedirect",
        wire_name: "redirect_delete",
        audit_code: "redirect_deleted",
        event: "RedirectDeleted",
        title: "Delete a redirect",
        description: "Deletes a redirect permanently, a manual or an automatic one; redirects \
                      never go to the trash. Needs the capability redirects.manage on the \
                      redirect's site.",
        needs: MANAGE,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: true,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let stored = stored_and_authorized(cx, self.redirect).await?;
        cx.carry(stored);
        Ok(())
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<DeletedRedirect>, Error> {
        let stored = cx.carried::<Redirect>().ok_or_else(Error::internal)?;
        let now = cx.now();
        let id = stored.id;
        cx.tx()
            .scope(async |tx| store::delete(&tx.framework(), id).await)
            .await?;
        let event = RedirectDeleted {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            redirect: stored.id,
            site: stored.site.clone(),
            from: stored.from.clone(),
            origin: stored.origin,
        };
        let audit = redirect_audit(
            &stored,
            json!({ "from": stored.from, "origin": stored.origin.as_str() }),
        );
        Ok(Outcome::changed(
            DeletedRedirect {},
            audit,
            vec![Box::new(event)],
        ))
    }
}

/// The stored redirect, after the principal was found to hold `redirects.manage` on its site.
///
/// # Errors
///
/// `NotFound` (`redirect`) for an unknown redirect, then `PermissionDenied`.
async fn stored_and_authorized(cx: &mut ActionCx<'_>, id: RedirectId) -> Result<Redirect, Error> {
    let stored = cx
        .tx()
        .scope(async |tx| store::find(&tx.framework(), id).await)
        .await?
        .ok_or_else(|| Error::not_found("redirect", id.to_string()))?;
    cx.access()
        .capability(
            cx.principal(),
            Capability::RedirectsManage,
            Some(&stored.site),
        )
        .await?;
    Ok(stored)
}

/// The audit draft of a redirect action: the redirect as the target, labelled with its `from`, and
/// its site.
fn redirect_audit(redirect: &Redirect, details: Value) -> AuditDraft {
    AuditDraft {
        target: Some(AuditTargetDraft {
            kind: TargetKind::Redirect,
            id: Some(redirect.id.as_uuid()),
            label: redirect.from.clone(),
        }),
        site: Some(redirect.site.clone()),
        site_group: None,
        details,
    }
}

/// A target as it is stored: an absolute URL in the form `sanitize_url` cleaned it to; a path and a
/// leaf as given.
fn cleaned(to: &RedirectTarget) -> RedirectTarget {
    match to {
        RedirectTarget::Url(url) if !url.starts_with('/') => {
            RedirectTarget::Url(sanitize_url(url, UrlPolicy::Web).unwrap_or_else(|| url.clone()))
        }
        other => other.clone(),
    }
}

/// The checks of a redirect's `from` and `to`, as one action asks them.
struct Check<'a> {
    site: &'a str,
    /// The `from` as given, `None` when an update leaves it out.
    raw_from: Option<&'a str>,
    /// The normalized `from` the redirect will have.
    from: &'a str,
    /// The target as given and cleaned, `None` when an update leaves it out.
    to: Option<&'a RedirectTarget>,
    /// The redirect being changed, which is no duplicate of itself.
    own: Option<RedirectId>,
}

impl Check<'_> {
    /// The problems of the given members: at most one on `from` and one on `to`, each the first
    /// that applies in the order of the rules, `from` first.
    async fn problems(
        &self,
        tx: &mut Tx,
        schema: &SchemaDescription,
    ) -> Result<Vec<Problem>, Error> {
        let mut problems = Vec::new();
        if let Some(raw) = self.raw_from
            && let Some(key) = self.path_problem(tx, schema, raw).await?
        {
            problems.push(problem("from", key));
        }
        if let Some(to) = self.to {
            if let Some(key) = self.target_problem(tx, schema, to).await? {
                problems.push(problem("to", key));
            } else if let Some(found) = self.self_problem(tx, to).await? {
                problems.push(found);
            }
        }
        Ok(problems)
    }

    /// The key of the first rule that the `from` breaks.
    async fn path_problem(
        &self,
        tx: &mut Tx,
        schema: &SchemaDescription,
        raw: &str,
    ) -> Result<Option<&'static str>, Error> {
        if !raw.starts_with('/') {
            return Ok(Some(keys::FROM_FORMAT));
        }
        let from = self.from;
        let reserved = from
            .split('/')
            .nth(1)
            .is_some_and(|segment| RESERVED_SEGMENTS.contains(&segment));
        if from.contains(['?', '#'])
            || from.contains("//")
            || from.chars().any(|c| c.is_whitespace() || c.is_control())
            || from.chars().count() > MAX_PATH_CHARS
            || reserved
        {
            return Ok(Some(keys::FROM_INVALID));
        }
        if answers(&*tx, schema, self.site, from).await? {
            return Ok(Some(keys::PATH_IN_USE));
        }
        let (site, own) = (self.site, self.own);
        let duplicate = tx
            .scope(async |tx| store::find_from(&tx.framework(), site, from).await)
            .await?
            .is_some_and(|other| Some(other.id) != own);
        Ok(duplicate.then_some(keys::DUPLICATE))
    }

    /// `redirect.targetInvalid` when the target is neither a path within the site nor a web URL,
    /// or a leaf that is not a routable leaf in the tree of the site's group.
    async fn target_problem(
        &self,
        tx: &mut Tx,
        schema: &SchemaDescription,
        to: &RedirectTarget,
    ) -> Result<Option<&'static str>, Error> {
        let valid = match to {
            RedirectTarget::Url(url) => is_site_path(url) || is_web_url(url),
            RedirectTarget::Leaf(leaf) => tx.head(*leaf, self.site).await?.is_some_and(|summary| {
                summary.trashed_in.is_none()
                    && schema
                        .content_type(&summary.content_type)
                        .is_some_and(|def| def.routable)
            }),
        };
        Ok((!valid).then_some(keys::TARGET_INVALID))
    }

    /// `redirect.self` on `to` when the target leads back to `from`: a path whose path part is
    /// `from`, or from which the site's URL redirects reach `from` within [`REDIRECT_MAX_HOPS`]
    /// hops, or a leaf whose path on the site is `from`.
    async fn self_problem(
        &self,
        tx: &mut Tx,
        to: &RedirectTarget,
    ) -> Result<Option<Problem>, Error> {
        let from = self.from;
        let loops = match to {
            RedirectTarget::Leaf(leaf) => tx
                .head(*leaf, self.site)
                .await?
                .is_some_and(|summary| summary.path.as_deref() == Some(from)),
            RedirectTarget::Url(url) if url.starts_with('/') => {
                let site = self.site;
                let start = path_part(url).to_owned();
                tx.scope(async |tx| -> Result<bool, Error> {
                    let mut current = start;
                    if current == from {
                        return Ok(true);
                    }
                    for _ in 0..REDIRECT_MAX_HOPS {
                        let next = store::find_from(&tx.framework(), site, &current).await?;
                        let Some(Redirect {
                            to: RedirectTarget::Url(next),
                            ..
                        }) = next
                        else {
                            return Ok(false);
                        };
                        if !next.starts_with('/') {
                            return Ok(false);
                        }
                        current = path_part(&next).to_owned();
                        if current == from {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                })
                .await?
            }
            RedirectTarget::Url(_) => false,
        };
        Ok(loops.then(|| problem("to", keys::SELF)))
    }
}

/// A problem of tier `save` on an input member.
fn problem(member: &str, key: &str) -> Problem {
    Problem::new(FieldPath::root().child(member), key, Tier::Save)
}

/// A path within the site: it starts with `/`, its second character is neither `/` nor `\`, and it
/// has no whitespace or control character and at most 2000 characters.
fn is_site_path(url: &str) -> bool {
    let mut chars = url.chars();
    chars.next() == Some('/')
        && !matches!(chars.next(), Some('/' | '\\'))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
        && url.chars().count() <= MAX_PATH_CHARS
}

/// An absolute `http` or `https` URL that `sanitize_url` lets through, of at most 2000 characters.
fn is_web_url(url: &str) -> bool {
    sanitize_url(url, UrlPolicy::Web).is_some_and(|clean| clean.chars().count() <= MAX_PATH_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_path_and_a_web_url_are_targets() {
        assert!(is_site_path("/contact"));
        assert!(is_site_path("/diensten#top"));
        assert!(!is_site_path("//evil.example"));
        assert!(!is_site_path("/\\evil.example"));
        assert!(!is_site_path("/a b"));
        assert!(!is_site_path("contact"));
        assert!(is_web_url("https://example.com/c?x=1"));
        assert!(!is_web_url("ftp://example.com"));
        assert!(!is_web_url("javascript:alert(1)"));
        assert!(!is_site_path(&format!("/{}", "a".repeat(2000))));
    }
}
