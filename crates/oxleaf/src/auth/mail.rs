//! The two mails of Oxleaf's admin users (docs/spec/editorial-access.md 11.8): the invitation
//! ([`InvitationMail`]) and the password reset ([`PasswordResetMail`]), each a
//! `laravel::mail::Mailable`.
//!
//! Each is plain text, written in the recipient's admin language, and holds exactly one link,
//! built from the admin origin (`OXLEAF_ADMIN_URL`): `{origin}/admin/invitation/#{token}` and
//! `{origin}/admin/reset-password/#{token}`. The token travels in the fragment, never in the path
//! (D-FIT-13): the framework's request span and every log line carry the raw path, and a browser
//! never sends the fragment. The mail is sent with `laravel::mail::to(..).send(..)` inside the
//! operation's transaction ("Framework assumptions to verify" #6): the send calls the mailer's
//! transport at once and reports a failed hand-off, so the operation rolls its transaction back
//! and answers `Unavailable`, with nothing of that transaction stored; `queue` and
//! `send_background` would report it only after the commit. The attempt `password_forgot` counted
//! before, in a unit of its own (11.4), stays counted. In test mode the app's default mailer is
//! the test kit's mailbox (docs/spec/harness.md 5.7).

use std::fmt;

use laravel::mail::{Mailable, Message};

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
    /// The path of the admin screen the link opens; the token follows as its fragment.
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

    /// The link of a mail: the screen's URL on the admin origin, with the token as its fragment.
    fn link(self, admin_origin: &str, token: &str) -> String {
        format!(
            "{}{}#{token}",
            admin_origin.trim_end_matches('/'),
            self.path()
        )
    }
}

/// The link of an invitation (11.6, 11.8): `{admin origin}/admin/invitation/#{token}`.
/// `InviteUser`, `ResendInvitation` and `oxleaf:user --invite` hand it out.
pub(crate) fn invitation_link(admin_origin: &str, token: &str) -> String {
    Kind::Invitation.link(admin_origin, token)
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

/// What both mails hold: the name they greet, their language and their one link.
#[derive(Clone)]
struct Letter {
    name: String,
    language: AdminLanguage,
    link: String,
}

impl Letter {
    fn new(kind: Kind, admin_origin: &str, to: Recipient<'_>, token: &str) -> Letter {
        Letter {
            name: to.name.to_owned(),
            language: to.language,
            link: kind.link(admin_origin, token),
        }
    }

    fn message(&self, kind: Kind) -> Message {
        Message::new()
            .subject(kind.subject(self.language))
            .text(kind.text(self.language, &self.name, &self.link))
    }

    /// The `Debug` form: the link's token is left out (11.5).
    fn debug(&self, f: &mut fmt::Formatter<'_>, type_name: &str) -> fmt::Result {
        let screen = self.link.split_once('#').map_or("", |(screen, _)| screen);
        f.debug_struct(type_name)
            .field("name", &self.name)
            .field("language", &self.language)
            .field("link", &format_args!("{screen}#[redacted]"))
            .finish()
    }
}

/// The invitation mail (11.6, 11.8): its subject and text in the invited user's language, with
/// the one link to the invitation screen. Its `Debug` form leaves the token out.
#[derive(Clone)]
pub struct InvitationMail(Letter);

impl InvitationMail {
    /// The link the mail holds: `{admin origin}/admin/invitation/#{token}`.
    #[must_use]
    pub fn link(&self) -> &str {
        &self.0.link
    }

    /// The language the mail is written in.
    #[must_use]
    pub fn language(&self) -> AdminLanguage {
        self.0.language
    }
}

impl Mailable for InvitationMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(self.0.message(Kind::Invitation))
    }
}

impl fmt::Debug for InvitationMail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.debug(f, "InvitationMail")
    }
}

/// The password reset mail (11.5, 11.8): its subject and text in the user's language, with the
/// one link to the reset screen. Its `Debug` form leaves the token out.
#[derive(Clone)]
pub struct PasswordResetMail(Letter);

impl PasswordResetMail {
    /// The link the mail holds: `{admin origin}/admin/reset-password/#{token}`.
    #[must_use]
    pub fn link(&self) -> &str {
        &self.0.link
    }

    /// The language the mail is written in.
    #[must_use]
    pub fn language(&self) -> AdminLanguage {
        self.0.language
    }
}

impl Mailable for PasswordResetMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(self.0.message(Kind::PasswordReset))
    }
}

impl fmt::Debug for PasswordResetMail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.debug(f, "PasswordResetMail")
    }
}

/// Sends the invitation mail (11.6, 11.8) inside the operation's transaction: `InviteUser` and
/// `ResendInvitation` send it once the invitation is stored.
///
/// # Errors
///
/// `Unavailable` when the hand-off fails; the caller rolls `tx` back, so nothing of it is stored.
///
/// # Panics
///
/// Panics outside an app (a request, a console command, a job or `Application::scope`).
pub(crate) async fn send_invitation(
    tx: &mut Tx,
    to: Recipient<'_>,
    token: &str,
) -> Result<(), Error> {
    let admin_origin = tx.shared().sites.admin_origin().to_owned();
    let mail = InvitationMail(Letter::new(Kind::Invitation, &admin_origin, to, token));
    send(to.email, mail, token).await
}

/// Sends the password reset mail (11.5, 11.8) inside the operation's transaction.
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
    let admin_origin = tx.shared().sites.admin_origin().to_owned();
    let mail = PasswordResetMail(Letter::new(Kind::PasswordReset, &admin_origin, to, token));
    send(to.email, mail, token).await
}

async fn send(to: &str, mail: impl Mailable, token: &str) -> Result<(), Error> {
    match laravel::mail::to(to.to_owned()).send(mail).await {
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

    /// The subject and the text of a letter.
    fn composed(kind: Kind, letter: &Letter) -> (&'static str, String) {
        (
            kind.subject(letter.language),
            kind.text(letter.language, &letter.name, &letter.link),
        )
    }

    #[test]
    fn the_reset_mail_holds_the_text_of_11_8_and_one_link_with_the_token_as_its_fragment() {
        let letter = Letter::new(
            Kind::PasswordReset,
            "http://localhost:8000",
            to(AdminLanguage::En),
            TOKEN,
        );

        assert_eq!(
            letter.link,
            format!("http://localhost:8000/admin/reset-password/#{TOKEN}")
        );
        assert_eq!(
            composed(Kind::PasswordReset, &letter),
            (
                "Reset your Oxleaf password",
                format!(
                    "Hi Eddie Editor, use this link within 60 minutes to choose a new password: \
                     http://localhost:8000/admin/reset-password/#{TOKEN}. If you didn't ask for \
                     this, you can ignore this mail."
                )
            )
        );
    }

    #[test]
    fn the_invitation_mail_holds_the_text_of_11_8_and_one_link_with_the_token_as_its_fragment() {
        // A trailing `/` of the origin does not double the slash.
        let letter = Letter::new(
            Kind::Invitation,
            "https://admin.oxleaf.test/",
            to(AdminLanguage::En),
            TOKEN,
        );

        assert_eq!(
            composed(Kind::Invitation, &letter),
            (
                "You're invited to Oxleaf",
                format!(
                    "Hi Eddie Editor, you've been invited to manage content in Oxleaf. Set your \
                     password within 7 days: https://admin.oxleaf.test/admin/invitation/#{TOKEN}"
                )
            )
        );
        assert_eq!(
            invitation_link("https://admin.oxleaf.test/", TOKEN),
            letter.link
        );
    }

    #[test]
    fn a_dutch_recipient_gets_the_dutch_subject_and_text_with_the_same_link() {
        let reset = Letter::new(
            Kind::PasswordReset,
            "http://localhost:8000",
            to(AdminLanguage::Nl),
            TOKEN,
        );
        let invitation = Letter::new(
            Kind::Invitation,
            "http://localhost:8000",
            to(AdminLanguage::Nl),
            TOKEN,
        );

        assert_eq!(
            composed(Kind::PasswordReset, &reset),
            (
                "Stel je Oxleaf-wachtwoord opnieuw in",
                format!(
                    "Hoi Eddie Editor, gebruik deze link binnen 60 minuten om een nieuw wachtwoord \
                     te kiezen: http://localhost:8000/admin/reset-password/#{TOKEN}. Heb je hier \
                     niet om gevraagd, dan kun je deze mail negeren."
                )
            )
        );
        assert_eq!(
            composed(Kind::Invitation, &invitation),
            (
                "Je bent uitgenodigd voor Oxleaf",
                format!(
                    "Hoi Eddie Editor, je bent uitgenodigd om content te beheren in Oxleaf. Stel \
                     je wachtwoord binnen 7 dagen in: \
                     http://localhost:8000/admin/invitation/#{TOKEN}"
                )
            )
        );
        // Each text holds the link once.
        for (kind, letter) in [(Kind::PasswordReset, reset), (Kind::Invitation, invitation)] {
            let (_, text) = composed(kind, &letter);
            assert_eq!(text.matches("http://").count(), 1, "{text}");
        }
    }

    #[test]
    fn the_debug_forms_of_the_mails_name_no_token() {
        let invitation = InvitationMail(Letter::new(
            Kind::Invitation,
            "http://localhost:8000",
            to(AdminLanguage::En),
            TOKEN,
        ));
        let reset = PasswordResetMail(Letter::new(
            Kind::PasswordReset,
            "http://localhost:8000",
            to(AdminLanguage::En),
            TOKEN,
        ));

        let debug = format!("{invitation:?} {reset:?}");

        assert!(!debug.contains(TOKEN), "{debug}");
        assert!(
            debug.contains("http://localhost:8000/admin/invitation/#[redacted]"),
            "{debug}"
        );
        assert!(
            debug.contains("http://localhost:8000/admin/reset-password/#[redacted]"),
            "{debug}"
        );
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
            [format!("http://localhost:8000/admin/invitation/#{token}")]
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
