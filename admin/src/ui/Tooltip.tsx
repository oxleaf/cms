import { Tooltip as Base } from "@base-ui/react/tooltip";
import type { ReactElement } from "react";

/** A short supplementary label shown on hover and focus of `trigger`. */
export function Tooltip({ text, trigger }: { text: string; trigger: ReactElement }) {
  return (
    <Base.Root>
      <Base.Trigger render={trigger} />
      <Base.Portal>
        <Base.Positioner sideOffset={6} className="z-30">
          <Base.Popup className="rounded-sm bg-text px-2 py-1 text-xs text-inverse">
            {text}
          </Base.Popup>
        </Base.Positioner>
      </Base.Portal>
    </Base.Root>
  );
}
