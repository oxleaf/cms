//! The mailbox of test mode: every mail an app hands to its mailer is captured, never sent.
//!
//! In test mode `OxleafServiceProvider` adds the mailer `oxleaf-mailbox` and makes it the app's
//! default, and registers its transport, which keeps each mail in the app's [`Mailbox`]. One
//! mailbox per app, so two apps in one process capture separately. `TestApp::mailbox` reads it,
//! `TestApp::fail_next_mail` makes the next hand-off fail, and the test-mode endpoint
//! `GET /__oxleaf/test/mail` answers the same list; a reset empties it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use laravel::config::Config;
use laravel::config::mail::MailerConfig;
use laravel::container::Registrar;
use laravel::mail::{Email, SentMessage, Transport};
use serde::Serialize;

/// The name of the mailer, and of its driver, that captures the mails of test mode.
pub(crate) const MAILER: &str = "oxleaf-mailbox";

/// One captured mail: the recipients, the subject, the plain text and the URLs found in the text,
/// in order.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct CapturedMail {
    /// The recipients' addresses, separated by `, ` when there are several.
    pub to: String,
    /// The subject line.
    pub subject: String,
    /// The plain-text body; empty when the mail has none.
    pub text: String,
    /// The `http://` and `https://` URLs in the plain text, in order, fragments included.
    pub links: Vec<String>,
}

/// The mails one app handed to its mailer, oldest first, and whether the next hand-off fails.
#[derive(Debug, Default)]
pub(crate) struct Mailbox {
    mails: Mutex<Vec<CapturedMail>>,
    fail_next: AtomicBool,
}

impl Mailbox {
    /// The captured mails, oldest first.
    pub(crate) fn mails(&self) -> Vec<CapturedMail> {
        self.mails
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Empties the mailbox and forgets a failure asked for (a test-mode reset).
    pub(crate) fn clear(&self) {
        self.mails
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.fail_next.store(false, Ordering::SeqCst);
    }

    /// Makes the next hand-off fail.
    pub(crate) fn fail_next(&self) {
        self.fail_next.store(true, Ordering::SeqCst);
    }

    /// Takes one hand-off: an error when a failure was asked for, else the mail is kept.
    fn take(&self, email: &Email) -> laravel::Result<SentMessage> {
        if self.fail_next.swap(false, Ordering::SeqCst) {
            return Err(laravel::Error::msg(
                "the test kit made this mail hand-off fail (fail_next_mail)",
            ));
        }
        let text = email.text().unwrap_or_default().to_owned();
        let mail = CapturedMail {
            to: email
                .to()
                .iter()
                .map(laravel::mail::Address::email)
                .collect::<Vec<_>>()
                .join(", "),
            subject: email.subject().to_owned(),
            links: links(&text),
            text,
        };
        self.mails
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(mail);
        Ok(SentMessage::default())
    }
}

/// The transport of the mailer `oxleaf-mailbox`.
struct Capture(Arc<Mailbox>);

impl Transport for Capture {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        self.0.take(email)
    }
}

/// The `config` phase of test mode: the mailer `oxleaf-mailbox` becomes the app's default, after
/// whatever `MAIL_MAILER` chose, so no mail leaves the process.
pub(crate) fn configure(config: &mut Config) {
    config.mail.add_mailer(MAILER, MailerConfig::custom(MAILER));
    config.mail.default = MAILER.to_owned();
}

/// The `register` phase of test mode: the app's mailbox, as a finished instance of its container,
/// and the driver whose transport fills it.
pub(crate) fn register(app: &mut Registrar) {
    let mailbox = Arc::new(Mailbox::default());
    app.instance_as::<Mailbox>(Arc::clone(&mailbox));
    app.mail().extend(MAILER, move |_app, _definition| {
        let mailbox = Arc::clone(&mailbox);
        async move { Ok(Capture(mailbox)) }
    });
}

/// The URLs in a text, in order: each run of characters that starts with `http://` or `https://`
/// and ends before white space, without the punctuation that ends a sentence or closes a bracket
/// after it (`…/reset-password/#abc.` gives `…/#abc`). A fragment stays: the reset and invitation
/// links carry their token in it.
pub(crate) fn links(text: &str) -> Vec<String> {
    const TRAILING: &[char] = &['.', ',', ';', ':', '!', '?', ')', ']', '}', '>', '"', '\''];
    let mut found = Vec::new();
    for word in text.split_whitespace() {
        let start = ["http://", "https://"]
            .iter()
            .filter_map(|scheme| word.find(scheme))
            .min();
        let Some(start) = start else {
            continue;
        };
        let url = word[start..].trim_end_matches(TRAILING);
        if !matches!(url, "http://" | "https://") {
            found.push(url.to_owned());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_the_urls_of_the_text_in_order_without_closing_punctuation() {
        let text = "Hi Eddie, use this link: http://localhost:8000/admin/reset-password/#a-B_9. \
                    Or (https://example.test/x?y=1&z=2), \"https://example.test/q\" and \
                    see<https://example.test/angle>. Not a link: http:// or ftp://example.test.";

        assert_eq!(
            links(text),
            [
                "http://localhost:8000/admin/reset-password/#a-B_9",
                "https://example.test/x?y=1&z=2",
                "https://example.test/q",
                "https://example.test/angle",
            ]
        );
        assert!(links("No link at all.").is_empty());
    }
}
