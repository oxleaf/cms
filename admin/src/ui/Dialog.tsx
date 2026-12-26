import { Dialog as Base } from "@base-ui/react/dialog";
import { clsx } from "clsx";
import { X } from "lucide-react";
import type { KeyboardEvent, ReactNode, RefObject } from "react";
import { t } from "../i18n";
import { buttonClass } from "./Button";
import { Icon } from "./Icon";

/** Why a dialog asks to close: Escape, a press outside it, or anything else (a close button). */
export type CloseReason = "escape" | "outside" | "other";

function reasonOf(details: { reason?: unknown } | undefined): CloseReason {
  const reason = details?.reason;
  if (reason === "escape-key") return "escape";
  if (reason === "outside-press") return "outside";
  return "other";
}

/**
 * A modal dialog with a title; `children` is its content and actions. `variant` `sheet` slides in
 * from the right edge (a slide-over) and is stacked over an open dialog. `onOpenChange` gets why it
 * closes; focus moves to `initialFocus` on open and to `finalFocus` on close. `onKeyDown` is the
 * popup's: React key events bubble through portals, so it also gets the keys of every dialog its
 * content opens (`ownKey` of lib/shortcuts tells them apart).
 */
export function Dialog({
  open,
  onOpenChange,
  title,
  description,
  initialFocus,
  finalFocus,
  variant = "center",
  size = "md",
  titleHidden = false,
  closeButton = false,
  onKeyDown,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean, reason: CloseReason) => void;
  title: string;
  description?: string;
  initialFocus?: RefObject<HTMLElement | null> | (() => HTMLElement | null);
  /** The element that gets focus on close; `false` leaves focus where it is. */
  finalFocus?: () => HTMLElement | boolean | null;
  variant?: "center" | "sheet";
  /** `palette`: the command palette's 640 px, its content running to the edges. */
  size?: "md" | "lg" | "palette";
  /** The title names the dialog but is not shown. */
  titleHidden?: boolean;
  /** A button "Close" beside the title, for a dialog whose own buttons do not cancel. */
  closeButton?: boolean;
  onKeyDown?: (event: KeyboardEvent<HTMLDivElement>) => void;
  children: ReactNode;
}) {
  return (
    <Base.Root
      open={open}
      onOpenChange={(next, details) => {
        onOpenChange(next, reasonOf(details));
      }}
    >
      <Base.Portal>
        <Base.Backdrop className="fixed inset-0 z-40 bg-overlay" />
        {/* `data-modal` tells the screens' window shortcuts that a dialog is open (lib/shortcuts). */}
        <Base.Popup
          data-modal=""
          {...(initialFocus === undefined
            ? {}
            : {
                initialFocus:
                  typeof initialFocus === "function" ? () => initialFocus() ?? true : initialFocus,
              })}
          {...(finalFocus === undefined ? {} : { finalFocus: () => finalFocus() ?? true })}
          {...(onKeyDown === undefined ? {} : { onKeyDown })}
          className={clsx(
            "z-40 overflow-y-auto border-border-default bg-surface-raised text-text shadow-modal",
            variant === "sheet"
              ? "fixed top-0 right-0 h-full w-full max-w-xl border-l p-6"
              : clsx(
                  "fixed top-[45%] left-1/2 max-h-[85vh] w-full -translate-x-1/2 -translate-y-1/2 border",
                  // On a phone a dialog is a sheet at the bottom of the screen.
                  size !== "palette" &&
                    "max-md:top-auto max-md:bottom-0 max-md:left-0 max-md:max-w-none max-md:translate-none max-md:border-x-0 max-md:border-b-0",
                  size === "palette" ? "max-w-[640px] overflow-hidden" : "p-6",
                  size === "lg" ? "max-w-2xl" : size === "md" ? "max-w-md" : null,
                ),
          )}
        >
          <Base.Title
            className={
              titleHidden ? "sr-only" : clsx("text-dialog font-semibold", closeButton && "pr-12")
            }
          >
            {title}
          </Base.Title>
          {closeButton ? (
            <Base.Close
              aria-label={t("common.close")}
              className={buttonClass("ghost", "absolute top-4 right-4 w-control px-0!")}
            >
              <Icon icon={X} name="x" />
            </Base.Close>
          ) : null}
          {description === undefined ? null : (
            <Base.Description className="mt-2 text-base text-muted">{description}</Base.Description>
          )}
          <div className={titleHidden ? undefined : "mt-4"}>{children}</div>
        </Base.Popup>
      </Base.Portal>
    </Base.Root>
  );
}
