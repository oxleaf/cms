//! The test extension `Zeta`: namespace `zeta`, the capability `zeta.notes.view` (install-wide),
//! the paged read `zeta_note_list` and the resource `zeta.notes`. The Administrator holds the
//! capability through `all_capabilities`.

use oxleaf::Error;
use oxleaf::action::{Permission, Read, ReadCx, ReadMeta};
use oxleaf::admin::resource::{Column, Resource, Table};
use oxleaf::prelude::*;
use oxleaf::query::Page;
use serde::{Deserialize, Serialize};

/// `zeta.notes.view`: install-wide.
pub(crate) const NOTES_VIEW: ExtensionCapability = ExtensionCapability::install("zeta.notes.view");

fn both(english: &str, dutch: &str) -> Label {
    Label::new(english).with("nl", dutch)
}

/// The test extension `Zeta`.
pub(crate) struct Zeta;

impl Extension for Zeta {
    const NAMESPACE: &'static str = "zeta";
    const VERSION: &'static str = "0.0.1";

    fn label() -> Label {
        both("Zeta", "Zeta")
    }

    fn register(ext: &mut ExtensionBuilder) {
        ext.capability(NOTES_VIEW, both("View notes", "Notities bekijken"))
            .read::<NoteList>()
            .resource(
                Resource::new("notes", ("Notes", "Notities"))
                    .needs([Permission::Capability(NOTES_VIEW.into())])
                    .index(
                        Table::read("zeta_note_list")
                            .column(Column::text("name", ("Name", "Naam"))),
                    ),
            );
    }
}

/// One note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub(crate) struct Note {
    pub(crate) id: String,
    pub(crate) name: String,
}

/// The read `zeta_note_list`: one fixed note.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct NoteList {
    pub(crate) page: Option<u32>,
}

impl Read for NoteList {
    type Output = Page<Note>;
    const META: ReadMeta = ReadMeta {
        name: "zeta_note_list",
        struct_name: "NoteList",
        title: "List notes",
        description: "Lists one fixed note. A test read of the extension Zeta.",
        needs: &[Permission::Capability(Capability::Extension(NOTES_VIEW))],
        user_only: false,
        cli: false,
        mcp: false,
    };

    async fn run(self, _cx: &ReadCx<'_>) -> Result<Page<Note>, Error> {
        Ok(Page {
            total: 1,
            page: self.page.unwrap_or(1),
            per_page: 50,
            items: vec![Note {
                id: "n1".into(),
                name: "Note".into(),
            }],
        })
    }
}
