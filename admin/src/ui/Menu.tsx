import { Menu as Base } from "@base-ui/react/menu";
import type { ReactNode } from "react";

export interface MenuItem {
  label: string;
  onSelect: () => void;
}

/** A menu button: `trigger` is the button's content, `label` its accessible name. */
export function Menu({
  label,
  trigger,
  items,
}: {
  label: string;
  trigger: ReactNode;
  items: readonly MenuItem[];
}) {
  return (
    <Base.Root>
      <Base.Trigger
        aria-label={label}
        className="inline-flex h-8 items-center gap-2 rounded-md px-2 text-base text-text hover:bg-surface-sunken data-popup-open:bg-surface-sunken"
      >
        {trigger}
      </Base.Trigger>
      <Base.Portal>
        <Base.Positioner sideOffset={4} align="end" className="z-20">
          <Base.Popup className="min-w-48 rounded-lg border border-border-default bg-surface-raised py-1 text-text shadow-overlay">
            {items.map((item) => (
              <Base.Item
                key={item.label}
                onClick={item.onSelect}
                className="cursor-default px-3 py-1.5 text-base data-highlighted:bg-accent-subtle"
              >
                {item.label}
              </Base.Item>
            ))}
          </Base.Popup>
        </Base.Positioner>
      </Base.Portal>
    </Base.Root>
  );
}
