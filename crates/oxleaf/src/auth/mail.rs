//! The two mails of Oxleaf's admin users (docs/spec/editorial-access.md 11.8): the invitation
//! and the password reset.
//!
//! Each is plain text, written in the recipient's admin language, and holds exactly one link,
//! built from the admin origin (`OXLEAF_ADMIN_URL`): `{origin}/admin/invitation/{token}` and
//! `{origin}/admin/reset-password/{token}`. The mail is handed to the framework's mailer
//! (`laravel::mail`) inside the operation's transaction ("Framework assumptions to verify" #6):
//! the send calls the mailer's transport at once and reports a failed hand-off, so the operation
//! rolls back and answers `Unavailable` with nothing stored. In test mode the app's default
//! mailer is the test kit's mailbox (docs/spec/harness.md 5.7).

use super::{AdminLanguage, store::UserRecord};
use crate::action::{Error, ErrorData, ErrorKind};
use crate::storage::Tx;

/// Which of the two mails.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Invitation,
    PasswordReset,
}

impl Kind {
    /// The path of the link before the token.
    const fn path(self) -> &'static str {
        match self {
            Kind::Invitation => "/admin/invitation/",
            Kind::PasswordReset => "/admin/reset-password/",
        }
    }

    /// The subject in a language (the table of 11.8).
    const fn subject(self, language: AdminLanguage) -> &'static str {
        match (self, language) {
            (Kind::Invitation, AdminLanguage::En) => "You're invited to Oxleaf",
            (Kind::Invitation, AdminLanguage::Nl) => "Je bent uitgenodigd voor Oxleaf",
            (Kind::PasswordReset, AdminLanguage::En) => "Reset your Oxleaf password",
            (Kind::PasswordReset, AdminLanguage::Nl) => "Stel je Oxleaf-wachtwoord opnieuw in",
        }
    }

    /// The body in a language: the English text of 11.8, and a Dutch text that says the same.
    fn text(self, language: AdminLanguage, name: &str, link: &str) -> String {
        match (self, language) {
            (Kind::Invitation, AdminLanguage::En) => format!(
                "Hi {name}, you've been invited to manage content in Oxleaf. Set your password \
                 within 7 days: {link}"
            ),
            (Kind::Invitation, AdminLanguage::Nl) => format!(
                "Hoi {name}, je bent uitgenodigd om content te beheren in Oxleaf. Stel je \
                 wachtwoord binnen 7 dagen in: {link}"
            ),
            (Kind::PasswordReset, AdminLanguage::En) => format!(
                "Hi {name}, use this link within 60 minutes to choose a new password: {link}. If \
                 you didn't ask for this, you can ignore this mail."
            ),
            (Kind::PasswordReset, AdminLanguage::Nl) => format!(
                "Hoi {name}, gebruik deze link binnen 60 minuten om een nieuw wachtwoord te \
                 kiezen: {link}. Heb je hier niet om gevraagd, dan kun je deze mail negeren."
            ),
        }
    }
}

/// Who a mail goes to: the user's email as entered, the name it greets, and the language it is
/// written in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Recipient<'a> {
    pub(crate) email: &'a str,
    pub(crate) name: &'a str,
    pub(crate) language: AdminLanguage,
}

impl<'a> From<&'a UserRecord> for Recipient<'a> {
    fn from(user: &'a UserRecord) -> Self {
        Recipient {
            email: &user.email,
            name: &user.name,
            language: user.admin_language,
        }
    }
}

/// A composed mail. It has no `Debug` form: its text carries a token.
struct Mail {
    subject: &'static str,
    text: String,
}

/// Composes a mail for a recipient, with its one link from the admin origin.
fn compose(kind: Kind, admin_origin: &str, to: Recipient<'_>, token: &str) -> Mail {
    let link = format!(
        "{}{}{token}",
        admin_origin.trim_end_matches('/'),
        kind.path()
    );
    Mail {
        subject: kind.subject(to.language),
        text: kind.text(to.language, to.name, &link),
    }
}

/// Composes the invitation mail (11.6, 11.8) and hands it to the framework's mailer, inside the
/// operation's transaction: `InviteUser` and `ResendInvitation` send it once the invitation is
/// stored.
///
/// # Errors
///
/// `Unavailable` when the hand-off fails; the caller rolls `tx` back, so nothing is stored.
///
/// # Panics
///
/// Panics outside an app (a request, a console command, a job or `Application::scope`).
#[allow(dead_code, reason = "InviteUser and ResendInvitation (S-08) send it")]
pub(crate) async fn send_invitation(
    tx: &mut Tx,
    to: Recipient<'_>,
    token: &str,
) -> Result<(), Error> {
    send(tx, Kind::Invitation, to, token).await
}

/// Composes the password reset mail (11.5, 11.8) and hands it to the framework's mailer, inside
/// the operation's transaction.
///
/// # Errors
///
/// As [`send_invitation`].
///
/// # Panics
///
/// As [`send_invitation`].
pub(crate) async fn send_password_reset(
    tx: &mut Tx,
    to: Recipient<'_>,
    token: &str,
) -> Result<(), Error> {
    send(tx, Kind::PasswordReset, to, token).await
}

async fn send(tx: &mut Tx, kind: Kind, to: Recipient<'_>, token: &str) -> Result<(), Error> {
    let admin_origin = tx.shared().sites.admin_origin().to_owned();
    let mail = compose(kind, &admin_origin, to, token);
    let message = laravel::mail::Message::new()
        .subject(mail.subject)
        .text(mail.text);
    match laravel::mail::to(to.email.to_owned()).send(message).await {
        Ok(_) => Ok(()),
        Err(error) => {
            // The framework's error names the mailer and the transport's reason; the token never
            // leaves (11.5), even if a transport repeats the mail.
            let reason = format!("{error:#}").replace(token, "[redacted]");
            Err(Error::new(
                ErrorKind::Unavailable,
                format!("The mail could not be handed to the mailer: {reason}"),
                ErrorData::None,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "fixtureResetTokenFixtureResetTokenFixtureRe";

    fn to(language: AdminLanguage) -> Recipient<'static> {
        Recipient {
            email: "eddie@oxleaf.test",
            name: "Eddie Editor",
            language,
        }
    }

    #[test]
    fn the_reset_mail_holds_the_text_of_11_8_and_one_link() {
        let mail = compose(
            Kind::PasswordReset,
            "http://localhost:8000",
            to(AdminLanguage::En),
            TOKEN,
        );

        assert_eq!(mail.subject, "Reset your Oxleaf password");
        assert_eq!(
            mail.text,
            format!(
                "Hi Eddie Editor, use this link within 60 minutes to choose a new password: \
                 http://localhost:8000/admin/reset-password/{TOKEN}. If you didn't ask for this, \
                 you can ignore this mail."
            )
        );
    }

    #[test]
    fn the_invitation_mail_holds_the_text_of_11_8_and_one_link() {
        // A trailing `/` of the origin does not double the slash.
        let mail = compose(
            Kind::Invitation,
            "https://admin.oxleaf.test/",
            to(AdminLanguage::En),
            TOKEN,
        );

        assert_eq!(mail.subject, "You're invited to Oxleaf");
        assert_eq!(
            mail.text,
            format!(
                "Hi Eddie Editor, you've been invited to manage content in Oxleaf. Set your \
                 password within 7 days: https://admin.oxleaf.test/admin/invitation/{TOKEN}"
            )
        );
    }

    #[test]
    fn a_dutch_recipient_gets_the_dutch_subject_and_text_with_the_same_link() {
        let reset = compose(
            Kind::PasswordReset,
            "http://localhost:8000",
            to(AdminLanguage::Nl),
            TOKEN,
        );
        let invitation = compose(
            Kind::Invitation,
            "http://localhost:8000",
            to(AdminLanguage::Nl),
            TOKEN,
        );

        assert_eq!(reset.subject, "Stel je Oxleaf-wachtwoord opnieuw in");
        assert_eq!(
            reset.text,
            format!(
                "Hoi Eddie Editor, gebruik deze link binnen 60 minuten om een nieuw wachtwoord te \
                 kiezen: http://localhost:8000/admin/reset-password/{TOKEN}. Heb je hier niet om \
                 gevraagd, dan kun je deze mail negeren."
            )
        );
        assert_eq!(invitation.subject, "Je bent uitgenodigd voor Oxleaf");
        assert_eq!(
            invitation.text,
            format!(
                "Hoi Eddie Editor, je bent uitgenodigd om content te beheren in Oxleaf. Stel je \
                 wachtwoord binnen 7 dagen in: http://localhost:8000/admin/invitation/{TOKEN}"
            )
        );
        // Each text holds the link once.
        for mail in [reset, invitation] {
            assert_eq!(mail.text.matches("http://").count(), 1, "{}", mail.text);
        }
    }
}

#[cfg(all(test, feature = "testing"))]
mod kit_tests {
    use super::*;
    use crate::testing::{Fixture, TestApp};

    /// The invitation mail S-08's `InviteUser` sends: to the user, in the user's language, with
    /// the one link to the invitation screen (D-12 of the slice plan).
    #[laravel::test]
    async fn the_invitation_mail_reaches_the_mailbox_in_the_users_language() {
        let app = TestApp::fixture(Fixture::Ux).await;
        let token = "fixtureInviteTokenFixtureInviteTokenFixture";

        let result = app
            .scope(async || {
                let mut tx = app.storage().begin().await.expect("a transaction");
                let sent = send_invitation(
                    &mut tx,
                    Recipient {
                        email: "nieuw@oxleaf.test",
                        name: "Nieuw Persoon",
                        language: AdminLanguage::Nl,
                    },
                    token,
                )
                .await;
                tx.commit().await.expect("the commit");
                sent
            })
            .await;

        assert_eq!(result, Ok(()));
        let mails = app.mailbox();
        assert_eq!(mails.len(), 1, "{mails:?}");
        assert_eq!(mails[0].to, "nieuw@oxleaf.test");
        assert_eq!(mails[0].subject, "Je bent uitgenodigd voor Oxleaf");
        assert_eq!(
            mails[0].links,
            [format!("http://localhost:8000/admin/invitation/{token}")]
        );
        assert!(
            mails[0].text.starts_with("Hoi Nieuw Persoon, "),
            "{}",
            mails[0].text
        );
    }

    #[laravel::test]
    async fn a_failed_hand_off_is_unavailable_and_names_no_token() {
        let app = TestApp::fixture(Fixture::Ux).await;
        let token = "fixtureInviteTokenFixtureInviteTokenFixture";
        app.fail_next_mail();

        let result = app
            .scope(async || {
                let mut tx = app.storage().begin().await.expect("a transaction");
                let sent = send_invitation(
                    &mut tx,
                    Recipient {
                        email: "new@oxleaf.test",
                        name: "New Person",
                        language: AdminLanguage::En,
                    },
                    token,
                )
                .await;
                tx.rollback().await.expect("the rollback");
                sent
            })
            .await;

        let error = result.expect_err("the hand-off failed");
        assert_eq!(error.kind, ErrorKind::Unavailable, "{error}");
        assert_eq!(error.data, ErrorData::None);
        assert!(!error.message.contains(token), "{}", error.message);
        assert!(app.mailbox().is_empty());
    }
}
