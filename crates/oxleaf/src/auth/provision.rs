//! Provisioning: creating users, invitations and agent tokens without an acting user, for
//! `oxleaf:user` and for seeds.
//!
//! The functions run inside the caller's `Tx`: they check the form rules of a user (and the
//! password rule) or of a token, but no permission, write no audit entry and send no mail. The
//! actor of the user's first version is the `system` actor, and every time comes from the app
//! clock. They need no app context: the clock, the sites, the panels and the roles come with the
//! `Tx`.
//!
//! ```ignore
//! let mut tx = app.storage().begin().await?;
//! let user = oxleaf::auth::provision::user(&mut tx, ProvisionUser {
//!     id: None,
//!     name: "Zoe".to_owned(),
//!     email: "zoe@oxleaf.test".to_owned(),
//!     admin_language: AdminLanguage::En,
//!     password: Some(password),
//!     status: UserStatus::Active,
//!     assignments: vec![AssignmentInput { role: "manager".to_owned(), scope: Scope::SiteGroup("g".to_owned()), panels: PanelLimit::All }],
//!     last_sign_in_at: None,
//! }).await?;
//! tx.commit().await?;
//! ```
//!
//! [`token`] stores an agent token for its owner, with a fixed secret when one is given (a seed's),
//! else a new random one that nobody learns.
//!
//! [`first_administrator`] is the one read: the user a seeder acts as, so that an app never names
//! Oxleaf's tables. It runs inside the app, on its default connection, without a `Tx`.

use std::collections::BTreeMap;
use std::fmt;

use laravel::hash::Password;
use laravel::time::Timestamp;
use serde_json::json;
use sha2::{Digest as _, Sha256};

use super::store::{self, UserRecord};
use super::token::{self as tokens, TokenRecord};
use super::{AdminLanguage, AssignmentInput, PanelLimit, RoleAssignment, Scope, Theme, UserStatus};
use super::{LeafAction, password, secret};
use crate::action::{Error, ErrorData, ErrorKind, InputIssue};
use crate::audit::{ActorKind, ActorRef};
use crate::id::{AssignmentId, TokenId, UserId};
use crate::schema::{Email, FieldPath, Problem, Tier};
use crate::storage::{Shared, Tx};

/// The most characters a user's name has, after trimming.
const NAME_MAX: u32 = 120;

/// The message keys of the user form rules that are Oxleaf's own.
const EMAIL_TAKEN: &str = "users.emailTaken";
const ROLES_REQUIRED: &str = "users.rolesRequired";
const CHOOSE_PANEL: &str = "users.choosePanel";

/// A user to create without an acting user.
#[derive(Clone, PartialEq, Eq)]
pub struct ProvisionUser {
    /// A fixed identifier (a seed's `fixture_id("user.<name>")`); a new random one when `None`.
    pub id: Option<UserId>,
    /// The user's name: 1 to 120 characters after trimming; stored trimmed.
    pub name: String,
    /// The user's email address: a valid address no other user has; stored without surrounding
    /// blanks.
    pub email: String,
    /// The language of the admin for the user.
    pub admin_language: AdminLanguage,
    /// The password; `None` for a user without one (an invited user).
    pub password: Option<String>,
    /// The status the user is stored with.
    pub status: UserStatus,
    /// The user's role assignments: at least one; equal ones are stored once.
    pub assignments: Vec<AssignmentInput>,
    /// The time of the user's last sign-in, stored as given; `None` for a user who never signed
    /// in.
    pub last_sign_in_at: Option<Timestamp>,
}

/// The `Debug` form leaves the password out.
impl fmt::Debug for ProvisionUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProvisionUser")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("email", &self.email)
            .field("admin_language", &self.admin_language)
            .field("has_password", &self.password.is_some())
            .field("status", &self.status)
            .field("assignments", &self.assignments)
            .field("last_sign_in_at", &self.last_sign_in_at)
            .finish()
    }
}

/// Creates a user with its role assignments inside `tx`, and returns its identifier.
///
/// The user gets version 1, the theme `system`, `created_at` and `updated_at` from the app clock,
/// and the `system` actor as the actor of that version. The password is stored as its Argon2id
/// hash. Assignments that are equal in role, scope and panels are stored once; a panel named twice
/// in one limit counts once. An assignment's identifier is derived from the user's identifier and
/// its place in the stored list, so a seed that provisions the same user stores the same rows.
///
/// # Errors
///
/// - `InvalidInput` for a role, site group, site or panel handle that is not registered, or a panel
///   that is not one of the scope's site group.
/// - `ValidationFailed` with the problems of the form rules, in this order: `name` (1 to 120
///   characters after trimming: `validation.required`, `validation.maxLength`), `email`
///   (`validation.email`, then `users.emailTaken`), `password` (`auth.passwordTooShort`,
///   `auth.passwordTooLong`), `assignments` (`users.rolesRequired`), `assignments.{index}.panels`
///   (`users.choosePanel`).
/// - `Internal` when the database fails.
pub async fn user(tx: &mut Tx, input: ProvisionUser) -> Result<UserId, Error> {
    let now = tx.shared().clock.now();
    create(tx, input, &system(), now)
        .await
        .map(|created| created.id)
}

/// A user [`create`] stored: what `InviteUser` reports in its audit entry.
pub(super) struct Created {
    pub(super) id: UserId,
    /// Trimmed.
    pub(super) name: String,
    /// As entered, without surrounding blanks.
    pub(super) email: String,
    /// The assignments as stored: equal ones once, each panel named once.
    pub(super) assignments: Vec<AssignmentInput>,
}

/// Creates a user with its role assignments inside `tx` (the body of [`user`] and of
/// `InviteUser`): the form rules first, then the rows, with version 1, `created_at` and
/// `updated_at` at `now`, and `by` as the actor of that version.
///
/// # Errors
///
/// As [`user`].
pub(super) async fn create(
    tx: &mut Tx,
    input: ProvisionUser,
    by: &ActorRef,
    now: Timestamp,
) -> Result<Created, Error> {
    let shared = tx.shared();
    let resolved = resolve(&input.assignments, &shared)?;

    let mut problems = Vec::new();
    let name = input.name.trim().to_owned();
    problems.extend(name_problem(&name));
    let email = match email_check(tx, &input.email).await? {
        Ok(email) => Some(email),
        Err(problem) => {
            problems.push(problem);
            None
        }
    };
    if let Some(password) = &input.password {
        problems.extend(password::problem(password, "password"));
    }
    problems.extend(assignment_problems(&input.assignments));
    let Some(email) = email.filter(|_| problems.is_empty()) else {
        return Err(form_failed(problems));
    };

    let id = input.id.unwrap_or_else(UserId::new);
    let password_hash = match input.password {
        Some(password) => Some(password::hash(&Password::from(password)).await?),
        None => None,
    };
    store::insert_user(
        tx,
        &UserRecord {
            id,
            name: name.clone(),
            email: email.as_str().to_owned(),
            email_key: store::email_key(email.as_str()),
            password_hash,
            admin_language: input.admin_language,
            theme: Theme::System,
            status: input.status,
            last_sign_in_at: input.last_sign_in_at,
            version: 1,
            created_at: now,
            updated_at: now,
        },
        by,
    )
    .await?;
    let mut assignments = Vec::with_capacity(resolved.len());
    for (index, (site_group, assignment)) in resolved.into_iter().enumerate() {
        let stored = RoleAssignment {
            id: assignment_id(id, index),
            role: assignment.role.clone(),
            scope: assignment.scope.clone(),
            panels: assignment.panels.clone(),
        };
        store::insert_assignment(tx, id, &site_group, &stored, now).await?;
        assignments.push(assignment);
    }
    Ok(Created {
        id,
        name,
        email: email.as_str().to_owned(),
        assignments,
    })
}

/// The `system` actor as a record names it: the actor of a provisioned user's first version.
fn system() -> ActorRef {
    ActorRef {
        namespace: None,
        kind: ActorKind::System,
        user: None,
        name: None,
        token: None,
        token_name: None,
    }
}

/// The problem of the name rule for a trimmed name: 1 to 120 characters (`validation.required`,
/// `validation.maxLength` with `max`), on the path `name`.
pub(super) fn name_problem(trimmed: &str) -> Option<Problem> {
    let length = trimmed.chars().count();
    if length == 0 {
        Some(Problem::new(
            FieldPath::from("name"),
            "validation.required",
            Tier::Save,
        ))
    } else if length > NAME_MAX as usize {
        Some(
            Problem::new(FieldPath::from("name"), "validation.maxLength", Tier::Save)
                .with("max", NAME_MAX),
        )
    } else {
        None
    }
}

/// The email rules on the path `email`: a valid address (`validation.email`) that no user has as
/// `email_key` yet (`users.emailTaken`). The address without surrounding blanks when both hold.
pub(super) async fn email_check(tx: &mut Tx, email: &str) -> Result<Result<Email, Problem>, Error> {
    let Ok(email) = Email::try_from(email) else {
        return Ok(Err(Problem::new(
            FieldPath::from("email"),
            "validation.email",
            Tier::Save,
        )));
    };
    if store::email_key_taken(tx, &store::email_key(email.as_str())).await? {
        return Ok(Err(Problem::new(
            FieldPath::from("email"),
            EMAIL_TAKEN,
            Tier::Save,
        )));
    }
    Ok(Ok(email))
}

/// The assignment rules: at least one assignment (`users.rolesRequired` on `assignments`), and a
/// panel limit names at least one panel (`users.choosePanel` on `assignments.{index}.panels`).
pub(super) fn assignment_problems(assignments: &[AssignmentInput]) -> Vec<Problem> {
    let mut problems = Vec::new();
    if assignments.is_empty() {
        problems.push(Problem::new(
            FieldPath::from("assignments"),
            ROLES_REQUIRED,
            Tier::Save,
        ));
    }
    for (index, assignment) in assignments.iter().enumerate() {
        if matches!(&assignment.panels, PanelLimit::Only(panels) if panels.is_empty()) {
            problems.push(Problem::new(
                FieldPath::from(format!("assignments.{index}.panels")),
                CHOOSE_PANEL,
                Tier::Save,
            ));
        }
    }
    problems
}

/// `ValidationFailed` with the problems of the user form rules.
pub(super) fn form_failed(problems: Vec<Problem>) -> Error {
    Error::new(
        ErrorKind::ValidationFailed,
        "The user breaks the form rules.",
        ErrorData::ValidationFailed { problems },
    )
}

/// Stores the pending invitation of an invited user inside `tx`, replacing an earlier one, and
/// returns its token: `token` when one is given (a seed's fixed token), else a new secret of
/// 43 characters. The token is stored only as its hash; `created_at` comes from the app clock.
///
/// # Errors
///
/// - `InvalidInput` for a given token that is not 43 characters of unpadded base64url.
/// - `NotFound` (resource `user`) for an unknown user.
/// - `Conflict` with reason `not_invited` for a user who is not `invited`.
/// - `Internal` when the database fails or the system has no random bytes.
pub async fn invitation(
    tx: &mut Tx,
    user: UserId,
    token: Option<&str>,
    expires_at: Timestamp,
) -> Result<String, Error> {
    if let Some(token) = token
        && !secret::is_well_formed(token)
    {
        return Err(invalid(
            "/token",
            "format",
            "A token has 43 characters of unpadded base64url.",
        ));
    }
    let Some(record) = store::find_user(tx, user).await? else {
        return Err(Error::new(
            ErrorKind::NotFound,
            "No user has this identifier.",
            ErrorData::NotFound {
                resource: "user".to_owned(),
                id: Some(user.to_string()),
            },
        ));
    };
    if record.status != UserStatus::Invited {
        return Err(Error::new(
            ErrorKind::Conflict,
            "The user is not invited.",
            ErrorData::Conflict {
                reason: "not_invited".to_owned(),
                details: json!({}),
            },
        ));
    }
    let now = tx.shared().clock.now();
    replace_invitation(tx, user, token, now, expires_at).await
}

/// Stores the pending invitation of a user inside `tx`, replacing an earlier one, created at
/// `created_at`, and returns its token: `token` when one is given, else a new secret. The token
/// is stored only as its hash. It checks nothing (the callers do).
///
/// # Errors
///
/// `Internal` when the database fails or the system has no random bytes.
pub(super) async fn replace_invitation(
    tx: &mut Tx,
    user: UserId,
    token: Option<&str>,
    created_at: Timestamp,
    expires_at: Timestamp,
) -> Result<String, Error> {
    let secret = match token {
        Some(token) => secret::Secret::from_token(token.to_owned()),
        None => secret::Secret::generate()?,
    };
    store::replace_invitation(
        tx,
        derived_uuid("oxleaf.invitation", secret.hash.as_bytes()),
        user,
        &secret.hash,
        created_at,
        crate::clock::truncate_to_millis(expires_at),
    )
    .await?;
    Ok(secret.token)
}

/// An agent token to create for its owner without an acting user.
#[derive(Clone, PartialEq, Eq)]
pub struct ProvisionToken {
    /// A fixed identifier (a seed's `fixture_id("token.<name>")`); a new random one when `None`.
    pub id: Option<TokenId>,
    /// The user the token belongs to.
    pub owner: UserId,
    /// The token's name: 1 to 80 characters after trimming, unique among the owner's tokens.
    pub name: String,
    /// A fixed secret (`oxl_` and 43 characters of base64url, a seed's); a new random one when
    /// `None`.
    pub secret: Option<String>,
    /// Site handle to leaf actions: `view`, `edit`, `publish` and `delete`.
    pub scopes: BTreeMap<String, Vec<LeafAction>>,
    /// When the token expires, stored truncated to milliseconds.
    pub expires_at: Timestamp,
    /// `None` for a token that was never used.
    pub last_used_at: Option<Timestamp>,
}

/// The `Debug` form leaves the secret out.
impl fmt::Debug for ProvisionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProvisionToken")
            .field("id", &self.id)
            .field("owner", &self.owner)
            .field("name", &self.name)
            .field("has_secret", &self.secret.is_some())
            .field("scopes", &self.scopes)
            .field("expires_at", &self.expires_at)
            .field("last_used_at", &self.last_used_at)
            .finish()
    }
}

/// Creates an agent token for its owner inside `tx`, and returns its identifier.
///
/// The token is stored with the trimmed name, the scopes with `view` added to every site that has
/// another action, `created_at` from the app clock, and the secret only as its hash. The owner's
/// status and permissions are not checked: provisioning checks no permission.
///
/// # Errors
///
/// - `InvalidInput` for a given secret that is not `oxl_` and 43 characters of unpadded
///   base64url (pointer `/secret`), for a site handle that is not registered and for an action
///   other than `view`, `edit`, `publish` and `delete` (pointers into `/scopes`).
/// - `NotFound` (resource `user`) for an unknown owner.
/// - `ValidationFailed` with the problems of the token form rules, in this order: `name`
///   (`validation.required`, `validation.maxLength`, `tokens.nameTaken`), `scopes`
///   (`tokens.scopeRequired`).
/// - `Internal` when the database fails or the system has no random bytes.
pub async fn token(tx: &mut Tx, input: ProvisionToken) -> Result<TokenId, Error> {
    if let Some(secret) = &input.secret
        && !tokens::is_well_formed(secret)
    {
        return Err(invalid(
            "/secret",
            "format",
            "A token's secret is oxl_ and 43 characters of unpadded base64url.",
        ));
    }
    if store::find_user(tx, input.owner).await?.is_none() {
        return Err(Error::new(
            ErrorKind::NotFound,
            "No user has this identifier.",
            ErrorData::NotFound {
                resource: "user".to_owned(),
                id: Some(input.owner.to_string()),
            },
        ));
    }
    let shared = tx.shared();
    tokens::check_scopes(&input.scopes, &shared.sites)?;
    let name = input.name.trim();
    let problems = tokens::form_problems(tx, input.owner, name, &input.scopes).await?;
    if !problems.is_empty() {
        return Err(tokens::form_failed(problems));
    }
    let secret = match &input.secret {
        Some(secret) => tokens::known_secret(secret),
        None => tokens::new_secret()?,
    };
    let id = input.id.unwrap_or_else(TokenId::new);
    let truncate = crate::clock::truncate_to_millis;
    tokens::insert(
        tx,
        &TokenRecord {
            id,
            owner: input.owner,
            name: name.to_owned(),
            scopes: tokens::with_view(&input.scopes),
            created_at: truncate(shared.clock.now()),
            expires_at: truncate(input.expires_at),
            last_used_at: input.last_used_at.map(truncate),
        },
        &secret.hash,
    )
    .await?;
    Ok(id)
}

/// The user an app's seeder acts as before any session exists: the `active` user with the earliest
/// creation time who holds the role `administrator` on the site group `site_group` without a site
/// limit, on equal times the one with the lowest email; `None` when there is none, also for a
/// site group that is not registered.
///
/// Unlike the other functions of this module it needs the app: it reads on the app's default
/// connection, so it runs in a console command, a seeder or `Application::scope`. It checks no
/// permission and writes nothing.
///
/// ```ignore
/// let Some(user) = oxleaf::auth::provision::first_administrator("main").await? else {
///     return Err(laravel::Error::msg("No administrator found."));
/// };
/// ```
///
/// # Errors
///
/// - `Unavailable` when the database is busy.
/// - `Internal` outside an app, in an app without `OxleafServiceProvider`, and when the database
///   fails.
pub async fn first_administrator(site_group: &str) -> Result<Option<UserId>, Error> {
    if laravel::context::Context::current().is_none() {
        return Err(Error::new(
            ErrorKind::Internal,
            "oxleaf::auth::provision::first_administrator runs inside an app.",
            ErrorData::None,
        ));
    }
    let runtime = super::session::runtime().await?;
    store::first_administrator_in(&mut runtime.reader.exec(), site_group).await
}

/// Checks the handles of the assignments against the registration and returns, for each
/// assignment that is not equal to an earlier one, the handle of its scope's site group and the
/// assignment with each panel named once.
///
/// # Errors
///
/// `InvalidInput` (code `enum`, a pointer into `assignments`) for a role, site group, site or
/// panel handle that is not registered, or a panel of another site group.
pub(super) fn resolve(
    assignments: &[AssignmentInput],
    shared: &Shared,
) -> Result<Vec<(String, AssignmentInput)>, Error> {
    let mut resolved: Vec<(String, AssignmentInput)> = Vec::new();
    for (index, assignment) in assignments.iter().enumerate() {
        let at = |member: &str| format!("/assignments/{index}/{member}");
        if shared.roles.get(&assignment.role).is_none() {
            return Err(invalid(
                &at("role"),
                "enum",
                &format!("No role {:?} is registered.", assignment.role),
            ));
        }
        let site_group = match &assignment.scope {
            Scope::SiteGroup(handle) => shared
                .sites
                .group(handle)
                .map(|group| group.handle().to_owned())
                .ok_or_else(|| {
                    invalid(
                        &at("scope/site_group"),
                        "enum",
                        &format!("No site group {handle:?} is registered."),
                    )
                })?,
            Scope::Site(handle) => shared
                .sites
                .group_of(handle)
                .map(|group| group.handle().to_owned())
                .ok_or_else(|| {
                    invalid(
                        &at("scope/site"),
                        "enum",
                        &format!("No site {handle:?} is registered."),
                    )
                })?,
        };
        let panels = match &assignment.panels {
            PanelLimit::All => PanelLimit::All,
            PanelLimit::Only(panels) => {
                let known = shared.schema.panels(&site_group);
                let mut once: Vec<String> = Vec::new();
                for (n, panel) in panels.iter().enumerate() {
                    if !known.iter().any(|def| def.handle == *panel) {
                        return Err(invalid(
                            &at(&format!("panels/{n}")),
                            "enum",
                            &format!("The site group {site_group:?} has no panel {panel:?}."),
                        ));
                    }
                    if !once.contains(panel) {
                        once.push(panel.clone());
                    }
                }
                PanelLimit::Only(once)
            }
        };
        let assignment = AssignmentInput {
            role: assignment.role.clone(),
            scope: assignment.scope.clone(),
            panels,
        };
        if !resolved
            .iter()
            .any(|(_, earlier)| earlier.same_as(&assignment))
        {
            resolved.push((site_group, assignment));
        }
    }
    Ok(resolved)
}

fn invalid(pointer: &str, code: &str, message: &str) -> Error {
    Error::new(
        ErrorKind::InvalidInput,
        message,
        ErrorData::InvalidInput {
            issues: vec![InputIssue {
                pointer: pointer.to_owned(),
                code: code.to_owned(),
                message: message.to_owned(),
            }],
        },
    )
}

/// The identifier of the assignment at `index` of a provisioned user's stored list.
fn assignment_id(user: UserId, index: usize) -> AssignmentId {
    let mut name = user.as_bytes().to_vec();
    name.extend_from_slice(&u64::try_from(index).unwrap_or(u64::MAX).to_be_bytes());
    AssignmentId::from_uuid(derived_uuid("oxleaf.assignment", &name))
        .unwrap_or_else(|_| AssignmentId::new())
}

/// A UUID of version 8 (custom) from the SHA-256 of a domain and a name: the same input always
/// gives the same identifier, and two domains never meet.
fn derived_uuid(domain: &str, name: &[u8]) -> uuid::Uuid {
    let digest = Sha256::new()
        .chain_update(domain.as_bytes())
        .chain_update([0])
        .chain_update(name)
        .finalize();
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid::Uuid::from_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_identifiers_are_stable_custom_uuids() {
        let user: UserId = "0b7c0000-0000-4000-8000-000000000001"
            .parse()
            .expect("an id");

        let first = assignment_id(user, 0);
        assert_eq!(first, assignment_id(user, 0));
        assert_ne!(first, assignment_id(user, 1));
        assert_eq!(first.as_uuid().get_version_num(), 8);
        assert_eq!(first.as_uuid().get_variant(), uuid::Variant::RFC4122);
        assert_ne!(
            derived_uuid("oxleaf.invitation", b"x"),
            derived_uuid("oxleaf.assignment", b"x")
        );
    }

    #[test]
    fn the_debug_form_leaves_the_password_out() {
        let input = ProvisionUser {
            id: None,
            name: "Zoe".to_owned(),
            email: "zoe@oxleaf.test".to_owned(),
            admin_language: AdminLanguage::En,
            password: Some("oxleaf-fixture-password-1".to_owned()),
            status: UserStatus::Active,
            assignments: Vec::new(),
            last_sign_in_at: None,
        };

        let debug = format!("{input:?}");
        assert!(!debug.contains("oxleaf-fixture-password-1"), "{debug}");
        assert!(debug.contains("has_password: true"), "{debug}");
    }
}
