//! The descriptions of admin screens that an extension registers: a [`Resource`] (a screen of its
//! own) and a [`LeafSlot`] (a tab or card on the edit screen of a leaf).
//!
//! An extension registers them in its `register` with `ExtensionBuilder::resource` and
//! `ExtensionBuilder::leaf_slot`; their handle is `<namespace>.<name>`.

use crate::schema::Label;

/// A displayed string in English and Dutch: an `(English, Dutch)` pair, or a [`Label`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    en: String,
    nl: Option<String>,
}

impl Text {
    /// The English text.
    #[must_use]
    pub fn en(&self) -> &str {
        &self.en
    }

    /// The Dutch text, when there is one.
    #[must_use]
    pub fn nl(&self) -> Option<&str> {
        self.nl.as_deref()
    }
}

impl From<(&'static str, &'static str)> for Text {
    fn from((en, nl): (&'static str, &'static str)) -> Text {
        Text {
            en: en.to_owned(),
            nl: Some(nl.to_owned()),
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
            en: label.en().to_owned(),
            nl,
        }
    }
}

/// An admin screen of an extension: its records in a table, and their forms and details.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    name: &'static str,
    label: Text,
}

impl Resource {
    /// A resource named `name` (lowercase kebab-case), labelled `label` in the sidebar.
    #[must_use]
    pub fn new(name: &'static str, label: impl Into<Text>) -> Resource {
        Resource {
            name,
            label: label.into(),
        }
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
}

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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeafSlot {
    name: &'static str,
    kind: SlotKind,
    label: Text,
}

impl LeafSlot {
    /// A tab named `name` (lowercase kebab-case), labelled `label`.
    #[must_use]
    pub fn tab(name: &'static str, label: impl Into<Text>) -> LeafSlot {
        LeafSlot {
            name,
            kind: SlotKind::Tab,
            label: label.into(),
        }
    }

    /// A card named `name` (lowercase kebab-case), labelled `label`.
    #[must_use]
    pub fn card(name: &'static str, label: impl Into<Text>) -> LeafSlot {
        LeafSlot {
            name,
            kind: SlotKind::Card,
            label: label.into(),
        }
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
}
