// What the renderer shows when the server rejects a control's action: the control's own error
// text for the kind (or `kind:reason`), else the error toasts of the admin.

import { conflictReason, retryAfterSeconds, type AdminError } from "../data/errors";
import { t } from "../i18n";
import type { Toasts } from "../ui/Toast";
import { textOf, type TextScope } from "./texts";
import type { TextJson } from "./types";

/** Shows the toast of a rejected action. */
export function showActionError(
  error: AdminError,
  errors: Readonly<Record<string, TextJson>>,
  toasts: Toasts,
  scope: TextScope,
): void {
  const reason = conflictReason(error);
  const own =
    (reason === null ? undefined : errors[`${error.kind}:${reason}`]) ?? errors[error.kind];
  if (own !== undefined) {
    toasts.error(
      textOf(own, { ...scope, data: { ...asRecord(scope.data), error: error.payload } }),
    );
    return;
  }
  switch (error.kind) {
    case "permission_denied":
      toasts.error(t("error.actionDenied"));
      return;
    case "rate_limited":
      toasts.error(t("error.rateLimited", { seconds: retryAfterSeconds(error) ?? 0 }));
      return;
    default:
      toasts.persistent(t("error.actionFailed"));
  }
}

function asRecord(value: unknown): Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
}
