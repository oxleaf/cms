import { Popover as Base } from "@base-ui/react/popover";
import type { ReactElement, ReactNode, RefObject } from "react";

/** A popover opened by `trigger`, a button element. */
export function Popover({
  trigger,
  title,
  children,
}: {
  trigger: ReactElement;
  title?: string;
  children: ReactNode;
}) {
  return (
    <Base.Root>
      <Base.Trigger render={trigger} />
      <Base.Portal>
        <Base.Positioner sideOffset={8} className="z-20">
          <Base.Popup className="rounded-lg border border-border-default bg-surface-raised p-4 text-text shadow-overlay">
            {title === undefined ? null : (
              <Base.Title className="text-base font-semibold">{title}</Base.Title>
            )}
            {children}
          </Base.Popup>
        </Base.Positioner>
      </Base.Portal>
    </Base.Root>
  );
}

/**
 * A popover whose open state the caller owns, placed against `anchor` (an element that opened it,
 * such as a button or a menu's trigger). Its accessible name is `title`, shown as its heading
 * unless `hideTitle`. Focus moves to `initialFocus` on open and to `finalFocus` on close.
 */
export function AnchoredPopover({
  open,
  onOpenChange,
  anchor,
  title,
  hideTitle = false,
  initialFocus,
  finalFocus,
  className,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  anchor: Element | null | (() => Element | null);
  title: string;
  hideTitle?: boolean;
  initialFocus?: RefObject<HTMLElement | null> | (() => HTMLElement | null);
  /** An element, `false` to leave focus where it is, or `null` for the default. */
  finalFocus?: () => HTMLElement | boolean | null;
  className?: string;
  children: ReactNode;
}) {
  return (
    <Base.Root
      open={open}
      onOpenChange={(next) => {
        onOpenChange(next);
      }}
    >
      <Base.Portal>
        <Base.Positioner anchor={anchor} sideOffset={8} align="start" className="z-30">
          <Base.Popup
            {...(initialFocus === undefined
              ? {}
              : {
                  initialFocus:
                    typeof initialFocus === "function"
                      ? () => initialFocus() ?? true
                      : initialFocus,
                })}
            {...(finalFocus === undefined ? {} : { finalFocus: () => finalFocus() ?? true })}
            className={
              className ??
              "w-80 rounded-lg border border-border-default bg-surface-raised p-3 text-text shadow-overlay"
            }
          >
            <Base.Title className={hideTitle ? "sr-only" : "mb-2 text-base font-semibold"}>
              {title}
            </Base.Title>
            {children}
          </Base.Popup>
        </Base.Positioner>
      </Base.Portal>
    </Base.Root>
  );
}
