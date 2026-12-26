import { Toast as Base } from "@base-ui/react/toast";
import { clsx } from "clsx";
import { CircleAlert, CircleCheck } from "lucide-react";
import type { ReactNode } from "react";
import { t } from "../i18n";
import { Icon } from "./Icon";

/** A button of a toast ("View redirects", "View trash"). */
export interface ToastAction {
  label: string;
  onClick: () => void;
}

/** Where a screen's toasts go. */
export interface Toasts {
  /**
   * A success or info toast: `role="status"`, gone after 5 seconds, or after 10 seconds when it
   * offers an action.
   */
  success(text: string, action?: ToastAction): void;
  /** An error toast: `role="alert"`, stays until "Dismiss". */
  error(text: string): void;
  /** An error toast that stays until it is dismissed, with "Try again" when `retry` is given. */
  persistent(text: string, retry?: () => void): void;
}

type Kind = "success" | "error";

/** The lifetime of a success toast, and of a toast with an action. */
const SUCCESS_MS = 5_000;
const ACTION_MS = 10_000;

/** Toasts for the whole app; render `ToastRegion` once inside it. */
export function ToastProvider({ children }: { children: ReactNode }) {
  return (
    <Base.Provider limit={3} timeout={SUCCESS_MS}>
      {children}
    </Base.Provider>
  );
}

/** The toasts of the app, from inside `ToastProvider`. */
export function useToasts(): Toasts {
  const manager = Base.useToastManager();
  return {
    success(text, action) {
      manager.add({
        description: text,
        type: "success",
        timeout: action === undefined ? SUCCESS_MS : ACTION_MS,
        ...(action === undefined
          ? {}
          : { actionProps: { children: action.label, onClick: action.onClick } }),
      });
    },
    error(text) {
      manager.add({ description: text, type: "error", timeout: 0 });
    },
    persistent(text, retry) {
      manager.add({
        description: text,
        type: "error",
        timeout: 0,
        ...(retry === undefined
          ? {}
          : { actionProps: { children: t("common.tryAgain"), onClick: retry } }),
      });
    },
  };
}

/** The lifetime of a toast that offers an action ("Undo", "View redirects"). */
export const TOAST_ACTION_MS = ACTION_MS;

/** The region named "Notifications" at the bottom right, last in DOM order. */
export function ToastRegion() {
  const { toasts, close } = Base.useToastManager();
  return (
    <Base.Portal>
      <Base.Viewport
        aria-label={t("toast.region")}
        className="fixed right-4 bottom-[calc(var(--spacing-dock)+1rem)] z-40 flex w-90 max-w-[calc(100vw-2rem)] flex-col gap-2"
      >
        {toasts.map((toast) => {
          const kind: Kind = toast.type === "error" ? "error" : "success";
          return (
            <Base.Root
              key={toast.id}
              toast={toast}
              role={kind === "error" ? "alert" : "status"}
              // Base UI marks its default dialog role non-modal; a status or an alert takes no
              // `aria-modal`.
              aria-modal={undefined}
              className="border border-border-default bg-surface-raised px-4 py-3 text-base text-text shadow-overlay data-limited:hidden"
            >
              <Base.Content className="flex items-start gap-2.5">
                <span
                  className={clsx(
                    "mt-px shrink-0 [&>svg]:size-[18px]",
                    kind === "error" ? "text-danger" : "text-success",
                  )}
                >
                  {kind === "error" ? (
                    <Icon icon={CircleAlert} name="circle-alert" />
                  ) : (
                    <Icon icon={CircleCheck} name="circle-check" />
                  )}
                </span>
                <Base.Description className="flex-1" />
                {/* Plain buttons: Base UI hides its own action and close buttons from assistive
                    technology while the stack is collapsed, and these must stay reachable. */}
                {toast.actionProps === undefined ? null : (
                  <button
                    type="button"
                    className="text-sm leading-5 font-medium text-accent"
                    onClick={(event) => {
                      toast.actionProps?.onClick?.(event);
                      close(toast.id);
                    }}
                  >
                    {toast.actionProps.children}
                  </button>
                )}
                {kind === "error" ? (
                  <button
                    type="button"
                    className="text-sm leading-5 font-medium text-muted"
                    onClick={() => {
                      close(toast.id);
                    }}
                  >
                    {t("common.dismiss")}
                  </button>
                ) : null}
              </Base.Content>
            </Base.Root>
          );
        })}
      </Base.Viewport>
    </Base.Portal>
  );
}
