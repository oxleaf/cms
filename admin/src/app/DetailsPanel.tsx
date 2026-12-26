import { clsx } from "clsx";
import { X } from "lucide-react";
import { useRef, type ReactNode } from "react";
import { t } from "../i18n";
import { IconButton } from "../ui/Button";
import { Icon } from "../ui/Icon";
import { UNDER_BAR } from "./ActionBar";
import { LAYER_BACKDROP, useModalLayer } from "./modalLayer";

/**
 * The Details of an editor. As a `column` it stands at the right of the form, from the action bar
 * to the bottom of the screen. Otherwise it lies over the screen while `open`: from the right edge,
 * and on a phone across the whole screen. Its content is mounted once, so a slug that is being
 * typed survives a change of the layout.
 */
export function DetailsPanel({
  column,
  open,
  onClose,
  fallbackFocus,
  children,
}: {
  column: boolean;
  open: boolean;
  onClose: () => void;
  /** Gets the focus back when the control that opened it is gone. */
  fallbackFocus: () => HTMLElement | null;
  children: ReactNode;
}) {
  const ref = useRef<HTMLElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  const over = !column && open;
  useModalLayer(ref, over, { onClose, initialFocus: close, fallbackFocus });
  return (
    <>
      {over ? (
        <div
          {...LAYER_BACKDROP}
          aria-hidden="true"
          onClick={onClose}
          className="fixed inset-0 z-40 bg-overlay"
        />
      ) : null}
      <aside
        ref={ref}
        {...(over ? { role: "dialog", "aria-modal": true } : {})}
        aria-label={t("leaf.details")}
        className={clsx(
          "flex-col bg-surface-subtle",
          column
            ? clsx("ml-auto flex w-79 shrink-0 border-l border-border-default", UNDER_BAR.minHeight)
            : "fixed inset-y-0 right-0 z-40 w-89 overflow-y-auto overscroll-contain shadow-modal max-md:w-full",
          !column && (open ? "flex" : "hidden"),
        )}
      >
        {over ? (
          <div className="sticky top-0 z-10 flex h-17.25 shrink-0 items-center justify-between border-b border-border-default bg-surface pr-4 pl-6 max-md:h-19 max-md:pr-3">
            {/* The panel's name holds it. */}
            <span aria-hidden="true" className="text-dialog font-semibold">
              {t("leaf.details")}
            </span>
            <IconButton ref={close} label={t("common.close")} onClick={onClose}>
              <Icon icon={X} name="x" />
            </IconButton>
          </div>
        ) : null}
        {children}
      </aside>
    </>
  );
}
