import { Popover as Base } from "@base-ui/react/popover";
import type { ReactElement, ReactNode } from "react";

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
