//! `oxleaf:user` (docs/spec/starter-hosting.md 7): creates an admin user from the command line,
//! the first administrator of a new install and any later user when no administrator can sign in.
//!
//! ```text
//! oxleaf:user --email <email> --name <name> [--role <role handle>] [--scope <site group or site handle>]...
//!             [--language en|nl] [--password-stdin | --invite] [--json]
//! ```
//!
//! The command runs as `(System, Cli)` through `oxleaf::auth::provision`: no permission is
//! checked, no mail is sent and no audit entry is written (rules 3 and 4). Exit codes: 0 created,
//! 2 invalid input (nothing stored), 7 validation failed (the error as JSON on standard error,
//! nothing stored).

use std::str::FromStr as _;
use std::sync::Arc;

use laravel::console::{Command, Console, clap};
use serde_json::{Value, json};

use crate::action::{Error, ErrorKind};
use crate::auth::provision::{self, ProvisionUser};
use crate::auth::{AdminLanguage, AssignmentInput, PanelLimit, Roles, Scope, UserStatus};
use crate::site::SiteRegistry;
use crate::storage::Storage;

/// The role `oxleaf:user` assigns without `--role`.
const DEFAULT_ROLE: &str = "administrator";

/// What the command prints when it has no password source and standard input is not a terminal
/// (rule 1).
pub(crate) const NO_PASSWORD_SOURCE: &str = "Pass --password-stdin or --invite.";

/// Create an admin user: the first administrator of a new install, or any later user.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:user")]
pub(crate) struct UserCommand {
    /// The user's email address.
    #[arg(long)]
    email: String,
    /// The user's name.
    #[arg(long)]
    name: String,
    /// The role of every assignment the command creates [default: administrator].
    #[arg(long)]
    role: Option<String>,
    /// One assignment per scope: a site group or site handle. Repeatable [default: one per site
    /// group].
    #[arg(long)]
    scope: Vec<String>,
    /// The admin language: en or nl.
    #[arg(long, default_value = "en")]
    language: String,
    /// Read the password as the first line of standard input.
    #[arg(long)]
    password_stdin: bool,
    /// Create the user as invited, without a password, and print an invitation link.
    #[arg(long)]
    invite: bool,
    /// Print the result as one JSON object.
    #[arg(long)]
    json: bool,
}

impl Command for UserCommand {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let storage: Arc<dyn Storage> = laravel::resolve::<dyn Storage>().await?.into();
        let sites: Arc<SiteRegistry> = laravel::resolve::<SiteRegistry>().await?.into();
        let roles: Arc<Roles> = laravel::resolve::<Roles>().await?.into();
        Ok(match self.run(console, &*storage, &sites, &roles).await {
            Ok(code) => code,
            Err(Failure::Usage(message)) => {
                console.error(message);
                2
            }
            Err(Failure::Refused(error)) => {
                // The CLI conceals: a failed database's cause goes to the log, never to the
                // output (docs/spec/actions.md 4.5 item 3).
                error.report_cause();
                console.error(error.to_json().to_string());
                match error.kind {
                    ErrorKind::InvalidInput => 2,
                    ErrorKind::ValidationFailed => 7,
                    other => other.exit_code(),
                }
            }
        })
    }
}

/// Why nothing was created.
enum Failure {
    /// An option the command refuses itself: a plain sentence on standard error, exit 2.
    Usage(String),
    /// What provisioning refused: the error as JSON on standard error.
    Refused(Error),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Failure {
        Failure::Refused(error)
    }
}

impl UserCommand {
    async fn run(
        &self,
        console: &mut Console,
        storage: &dyn Storage,
        sites: &SiteRegistry,
        roles: &Roles,
    ) -> Result<u8, Failure> {
        let language = AdminLanguage::from_str(&self.language)
            .map_err(|_| Failure::Usage(format!("unknown language: {}", self.language)))?;
        let role = match &self.role {
            Some(role) if roles.get(role).is_none() => {
                return Err(Failure::Usage(format!("unknown role: {role}")));
            }
            Some(role) => role.clone(),
            None if roles.get(DEFAULT_ROLE).is_none() => {
                return Err(Failure::Usage(format!(
                    "no role has the handle {DEFAULT_ROLE}: pass --role"
                )));
            }
            None => DEFAULT_ROLE.to_owned(),
        };
        let scopes = self.scopes(sites)?;
        if self.password_stdin && self.invite {
            return Err(Failure::Usage(
                "Pass --password-stdin or --invite, not both.".to_owned(),
            ));
        }
        let password = if self.invite {
            None
        } else if self.password_stdin {
            Some(password_from_stdin()?)
        } else if super::stdin::is_terminal() {
            Some(prompted_password(console).await?)
        } else {
            return Err(Failure::Usage(NO_PASSWORD_SOURCE.to_owned()));
        };

        let email = self.email.trim().to_owned();
        let assignments: Vec<AssignmentInput> = scopes
            .iter()
            .map(|(scope, _)| AssignmentInput {
                role: role.clone(),
                scope: scope.clone(),
                panels: PanelLimit::All,
            })
            .collect();
        let status = if self.invite {
            UserStatus::Invited
        } else {
            UserStatus::Active
        };

        let mut tx = storage.begin().await.map_err(Error::from)?;
        let user = provision::user(
            &mut tx,
            ProvisionUser {
                id: None,
                name: self.name.clone(),
                email: email.clone(),
                admin_language: language,
                password,
                status,
                assignments,
                last_sign_in_at: None,
            },
        )
        .await?;
        let invitation = if self.invite {
            let shared = tx.shared();
            let expires_at = shared.clock.now() + crate::auth::INVITATION_LIFETIME;
            let token = provision::invitation(&mut tx, user, None, expires_at).await?;
            let url = crate::auth::mail::invitation_link(shared.sites.admin_origin(), &token);
            Some((crate::clock::truncate_to_millis(expires_at), url))
        } else {
            None
        };
        tx.commit().await.map_err(Error::from)?;

        let labels: Vec<&str> = scopes.iter().map(|(_, label)| label.as_str()).collect();
        if self.json {
            let mut output = json!({
                "user": user,
                "email": email,
                "status": status.as_str(),
                "assignments": scopes
                    .iter()
                    .map(|(scope, _)| {
                        let (site_group, site) = match scope {
                            Scope::SiteGroup(group) => (group.clone(), Value::Null),
                            Scope::Site(site) => (
                                sites
                                    .group_of(site)
                                    .map(|group| group.handle().to_owned())
                                    .unwrap_or_default(),
                                Value::from(site.as_str()),
                            ),
                        };
                        json!({ "role": role, "site_group": site_group, "site": site })
                    })
                    .collect::<Vec<Value>>(),
            });
            if let Some((_, url)) = &invitation {
                output["invitation_url"] = Value::from(url.as_str());
            }
            console.line(output.to_string());
        } else {
            console.line(format!(
                "Created user {email}: {role} on {}.",
                labels.join(", ")
            ));
            if let Some((expires_at, url)) = &invitation {
                console.line(format!(
                    "Invitation link (valid until {}): {url}",
                    crate::action::time_text(*expires_at)
                ));
            }
        }
        Ok(0)
    }

    /// The scope of each assignment with its handle as given: each `--scope` a site group or a
    /// site, once each; without `--scope`, every site group in declaration order.
    fn scopes(&self, sites: &SiteRegistry) -> Result<Vec<(Scope, String)>, Failure> {
        if self.scope.is_empty() {
            return Ok(sites
                .groups()
                .iter()
                .map(|group| {
                    let handle = group.handle().to_owned();
                    (Scope::SiteGroup(handle.clone()), handle)
                })
                .collect());
        }
        let mut scopes: Vec<(Scope, String)> = Vec::new();
        for handle in &self.scope {
            let scope = if sites.group(handle).is_some() {
                Scope::SiteGroup(handle.clone())
            } else if sites.site(handle).is_some() {
                Scope::Site(handle.clone())
            } else {
                return Err(Failure::Usage(format!("unknown scope: {handle}")));
            };
            if !scopes.iter().any(|(known, _)| *known == scope) {
                scopes.push((scope, handle.clone()));
            }
        }
        Ok(scopes)
    }
}

/// The first line of standard input, without its line ending (`--password-stdin`). Nothing else
/// is trimmed: a password keeps its spaces.
fn password_from_stdin() -> Result<String, Failure> {
    let mut line = String::new();
    super::stdin::read_line(&mut line).map_err(|error| {
        Failure::Usage(format!(
            "the password cannot be read from standard input: {error}"
        ))
    })?;
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    Ok(line)
}

/// The password typed twice on a terminal, without echo ("Framework assumptions to verify" #7
/// holds: the framework's password prompt masks the input). Two answers that differ, or a prompt
/// that cannot run, are invalid input.
async fn prompted_password(console: &mut Console) -> Result<String, Failure> {
    let first = console
        .password("Password")
        .required(true)
        .await
        .map_err(|_| Failure::Usage(NO_PASSWORD_SOURCE.to_owned()))?;
    let second = console
        .password("Repeat the password")
        .required(true)
        .await
        .map_err(|_| Failure::Usage(NO_PASSWORD_SOURCE.to_owned()))?;
    if first != second {
        return Err(Failure::Usage("The two passwords differ.".to_owned()));
    }
    Ok(first)
}
