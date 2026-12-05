//! The reads `audit_list` and `audit_get` (docs/spec/actions.md 8.3, editorial-access.md 14.3),
//! over [`AuditLog::list`](super::AuditLog::list) and [`AuditLog::get`](super::AuditLog::get).
//!
//! Both need the install-wide capability `audit.view`: its holder reads the entries of every site
//! and group. It is checked before the entry is looked up, so a principal without it gets
//! `PermissionDenied` whether or not the entry exists (actions.md 4.4 item 6).

use serde::{Deserialize, Serialize};

use super::{AuditEntry, AuditList, Page};
use crate::action::{Error, Permission, Read, ReadCx, ReadMeta};
use crate::auth::Capability;

/// What both reads need to be listed and to run.
const NEEDS: &[Permission] = &[Permission::Capability(Capability::AuditView)];

/// `audit_list`: one page of the audit entries that match the filters, newest first, 50 per page.
impl Read for AuditList {
    type Output = Page<AuditEntry>;
    const META: ReadMeta = ReadMeta {
        name: "audit_list",
        struct_name: "AuditList",
        title: "List audit entries",
        description: "Lists the audit entries newest first, 50 per page, filtered by actor, actor \
                      type, audit code, site, leaf and time. Needs the capability audit.view.",
        needs: NEEDS,
        user_only: false,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<Page<AuditEntry>, Error> {
        cx.access()
            .capability(cx.principal(), Capability::AuditView, None)
            .await?;
        cx.audit().list(self).await
    }
}

/// The input of `audit_get`: one audit entry, by its sequence number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AuditGet {
    /// The entry's sequence number.
    #[schemars(range(min = 1))]
    pub seq: u64,
}

/// `audit_get`: one audit entry with its details.
impl Read for AuditGet {
    type Output = AuditEntry;
    const META: ReadMeta = ReadMeta {
        name: "audit_get",
        struct_name: "AuditGet",
        title: "Get an audit entry",
        description: "Returns one audit entry with its details, by its sequence number. Needs \
                      the capability audit.view.",
        needs: NEEDS,
        user_only: false,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<AuditEntry, Error> {
        cx.access()
            .capability(cx.principal(), Capability::AuditView, None)
            .await?;
        cx.audit().get(self.seq).await
    }
}
