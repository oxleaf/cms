// What a control does with the outcome of its action: a failure is never shown as a success.

import type { AdminData } from "../data/client";
import { AdminError, actionErrorEffect, retryAfterSeconds } from "../data/errors";
import type { SessionStore } from "../data/session";
import { t, tEnum } from "../i18n";

/** Where a control's toasts go. */
export interface Toasts {
  success(text: string): void;
  error(text: string): void;
  /** A toast that stays until it is dismissed, with "Try again" when `retry` is given. */
  persistent(text: string, retry?: () => void): void;
}

export interface ActionRun<T> {
  data: AdminData;
  /**
   * The session store, which a `permission_denied` reads `ctx` into again, so the controls follow
   * the user's current access; `null` where there is none.
   */
  session: SessionStore | null;
  toasts: Toasts;
  /** The dispatch itself. */
  perform: () => Promise<T>;
  /** The success toast's text, when the control has one. */
  successText?: (result: T) => string;
  /** Reloads the current screen. */
  reload?: () => Promise<void>;
}

/**
 * Runs an action of a control and shows its outcome by the table of error kinds. Resolves with the
 * result, or `undefined` when the action failed.
 */
export async function runAction<T>(run: ActionRun<T>): Promise<T | undefined> {
  let result: T;
  try {
    result = await run.perform();
  } catch (error) {
    const failure =
      error instanceof AdminError ? error : new AdminError("internal", 0, String(error));
    switch (actionErrorEffect(failure.kind)) {
      case "denied":
        run.toasts.error(t("error.actionDenied"));
        await run.session?.refresh(run.data);
        break;
      case "rate_limited":
        run.toasts.error(t("error.rateLimited", { seconds: retryAfterSeconds(failure) ?? 0 }));
        break;
      case "failed_reload":
        run.toasts.error(t("error.actionFailed"));
        await run.reload?.();
        break;
      case "failed_brief":
      case "conflict":
        run.toasts.error(t("error.actionFailed"));
        break;
      case "failed":
        run.toasts.persistent(t("error.actionFailed"), () => {
          void runAction(run);
        });
        break;
      case "reauth":
      case "trashed":
      case "conflict_flow":
      case "in_use":
      case "problems":
        // The dialogs and the form handle these (the re-sign-in flow, the conflict flow, the
        // problems on the fields); the control shows nothing of its own.
        break;
    }
    return undefined;
  }
  if (run.successText !== undefined) run.toasts.success(run.successText(result));
  return result;
}

/** What an open dialog shows when a read it needs before it can act fails (admin-architecture 11.1). */
export interface ReadFailure {
  /** The text of the dialog's alert. */
  text: string;
  /** Whether the alert offers "Try again": only a transient failure can succeed when repeated. */
  retry: boolean;
}

/**
 * The alert of a failed read that an open dialog needs, by the table of error kinds: a transient
 * failure (`invalid_input`, `unavailable`, `internal`, `network`, an `unauthenticated` the
 * re-sign-in did not resolve, and `rate_limited` with its seconds) offers "Try again"; a refusal
 * shows its text without it, because repeating the read meets the same refusal.
 */
export function readFailure(error: unknown): ReadFailure {
  const failure =
    error instanceof AdminError ? error : new AdminError("internal", 0, String(error));
  switch (actionErrorEffect(failure.kind)) {
    case "failed":
    case "reauth":
      return { text: t("error.actionFailed"), retry: true };
    case "rate_limited":
      return {
        text: t("error.rateLimited", { seconds: retryAfterSeconds(failure) ?? 0 }),
        retry: true,
      };
    case "denied":
      return { text: t("error.actionDenied"), retry: false };
    default:
      return { text: tEnum("error.kind", failure.kind), retry: false };
  }
}

/**
 * After a failed read that an open dialog needs: a `permission_denied` reads `ctx` again into the
 * session store, as a refused action does, so the controls that offered the dialog follow the
 * user's current access.
 */
export function afterReadFailure(
  data: AdminData,
  session: SessionStore | null,
  error: unknown,
): void {
  if (error instanceof AdminError && error.kind === "permission_denied") {
    void session?.refresh(data);
  }
}
