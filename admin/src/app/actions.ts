// What a control does with the outcome of its action: a failure is never shown as a success.

import type { AdminData } from "../data/client";
import { AdminError, actionErrorEffect, retryAfterSeconds } from "../data/errors";
import { t } from "../i18n";

/** Where a control's toasts go. */
export interface Toasts {
  success(text: string): void;
  error(text: string): void;
  /** A toast that stays until it is dismissed, with "Try again" when `retry` is given. */
  persistent(text: string, retry?: () => void): void;
}

export interface ActionRun<T> {
  data: AdminData;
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
        await run.data.read("session_get", {}).catch(() => undefined);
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
