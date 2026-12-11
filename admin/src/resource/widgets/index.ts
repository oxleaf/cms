// The three named widgets of the admin. Descriptions reference them by name; nothing adds,
// replaces or wraps one.

import { AuditEntryPanel } from "./AuditEntry";
import { RoleAssignmentsEditor, RoleAssignmentsSummary } from "./RoleAssignments";
import { ScopeMatrixEditor, ScopeMatrixSummary } from "./ScopeMatrix";

export const widgets = Object.freeze({
  scope_matrix: Object.freeze({ Editor: ScopeMatrixEditor, Summary: ScopeMatrixSummary }),
  role_assignments: Object.freeze({
    Editor: RoleAssignmentsEditor,
    Summary: RoleAssignmentsSummary,
  }),
  audit_entry: Object.freeze({ Panel: AuditEntryPanel }),
});

export type WidgetName = keyof typeof widgets;

/** Whether a name is one of the three widgets. */
export function isWidget(name: string | null): name is WidgetName {
  return name !== null && Object.hasOwn(widgets, name);
}
