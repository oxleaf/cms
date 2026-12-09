//! Checking the stored documents against the current description after the migrations ran.

use super::{DocVariant, Migrations};
use crate::action::Error;
use crate::editorial::KnownTargets;
use crate::id::LeafId;
use crate::schema::{Problem, Tier};
use crate::storage::{DocKind, ScanSpec};

/// The stored copies `verify` reads per page of a scan.
const PAGE: u32 = 500;

/// A save-tier problem of one stored copy.
#[derive(Clone, Debug, PartialEq)]
pub struct DocProblem {
    /// The leaf of the stored copy.
    pub leaf: LeafId,
    /// The handle of the site of the stored copy.
    pub site: String,
    /// The working draft or the live version.
    pub variant: DocVariant,
    /// The save-tier problem.
    pub problem: Problem,
}

impl Migrations {
    /// The save-tier problems of every working draft and live version under the current
    /// description, the leaves in the trash included: the values a save would refuse. In the order
    /// of the content types, then of the stored copies (leaf, site, working draft before live
    /// version), then of the problems in each document. A leaf of a content type the description
    /// does not declare is outside the content model and is not checked.
    ///
    /// # Errors
    ///
    /// The storage errors of the reads: `Unavailable` for a busy database, else `Internal`.
    pub async fn verify(&self) -> Result<Vec<DocProblem>, Error> {
        let mut found = Vec::new();
        let content_types: Vec<String> = self
            .schema
            .content_types()
            .iter()
            .map(|def| def.handle.clone())
            .collect();
        for content_type in content_types {
            let mut after = None;
            loop {
                let page = self
                    .storage
                    .scan(&ScanSpec {
                        content_type: content_type.clone(),
                        kinds: vec![DocKind::Draft, DocKind::Live],
                        after: after.take(),
                        limit: PAGE,
                    })
                    .await?;
                for item in page.items {
                    let fields = &item.document.fields;
                    let Ok(references) = self.schema.references(&content_type, fields) else {
                        continue;
                    };
                    let targets = KnownTargets::load(&*self.storage, &item.site, &references)
                        .await?
                        .with_assets(&self.reader.exec(), &references)
                        .await?;
                    let Ok(problems) = self.schema.problems(&content_type, fields, &targets) else {
                        continue;
                    };
                    let variant = if item.kind == DocKind::Live {
                        DocVariant::LiveVersion
                    } else {
                        DocVariant::WorkingDraft
                    };
                    found.extend(
                        problems
                            .into_iter()
                            .filter(|problem| problem.tier == Tier::Save)
                            .map(|problem| DocProblem {
                                leaf: item.leaf,
                                site: item.site.clone(),
                                variant,
                                problem,
                            }),
                    );
                }
                match page.next {
                    Some(next) => after = Some(next),
                    None => break,
                }
            }
        }
        Ok(found)
    }
}
