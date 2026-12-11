// What a failed workflow action of a leaf screen shows (admin-architecture.md 11.1).

import type { AdminData } from "../data/client";
import { AdminError, retryAfterSeconds, staleInfo, trashInfo } from "../data/errors";
import type { SessionStore } from "../data/session";
import { t } from "../i18n";
import { actorName, type LeafConflict } from "../state/conflict";
import type { Toasts } from "../ui/Toast";

/**
 * The handler of a failed action on a leaf screen. On a form (`conflict` given), `stale_version`
 * runs the conflict flow and `trashed` opens the trashed dialog. Without a form (History),
 * `stale_version` says at once that the restore was not done and who changed the leaf, and reads
 * the screen again; a failed read does not take the toast back (11.1). `trashed` is shown as
 * `not_found`: the error toast and the screen read again.
 * `permission_denied` and `rate_limited` show their error toasts; every other kind the persistent
 * toast. A failure is never shown as a success.
 */
export function failureHandler(
  toasts: Toasts,
  conflict: LeafConflict | null,
  data: AdminData,
  sessionStore: SessionStore | null,
  reload: () => Promise<void>,
) {
  return (error: unknown) => {
    const failure =
      error instanceof AdminError ? error : new AdminError("internal", 0, String(error));
    switch (failure.kind) {
      case "stale_version": {
        if (conflict !== null) {
          void conflict.stale(failure);
          return;
        }
        const info = staleInfo(failure);
        toasts.error(t("revisions.notRestored", { actor: actorName(info?.actor ?? null) }));
        reload().catch((reason: unknown) => {
          console.error(reason);
        });
        return;
      }
      case "trashed": {
        if (conflict !== null) {
          const info = trashInfo(failure);
          conflict.trashed({ actor: info?.actor ?? null, at: info?.at ?? null });
          return;
        }
        toasts.error(t("error.actionFailed"));
        void reload();
        return;
      }
      case "permission_denied":
        toasts.error(t("error.actionDenied"));
        void sessionStore?.refresh(data);
        return;
      case "rate_limited":
        toasts.error(t("error.rateLimited", { seconds: retryAfterSeconds(failure) ?? 0 }));
        return;
      case "unauthenticated":
        return;
      default:
        toasts.persistent(t("error.actionFailed"));
    }
  };
}
