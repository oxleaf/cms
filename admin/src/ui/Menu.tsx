import { Menu as Base } from "@base-ui/react/menu";
import { clsx } from "clsx";
import { Check, ChevronRight } from "lucide-react";
import { useId, type ReactNode } from "react";
import { Icon } from "./Icon";

export interface MenuItem {
  label: string;
  /** Runs when the item is chosen; an item with `children` opens its submenu instead. */
  onSelect?: () => void;
  /** Shown but not available (`aria-disabled`). */
  disabled?: boolean;
  /** Why the item is not available: its accessible description. */
  description?: string;
  /** The items of a submenu. */
  children?: readonly MenuItem[];
  /** The item destroys or takes something away: its text is `danger` (admin-visual.md 5). */
  danger?: boolean;
}

const TRIGGER =
  "inline-flex h-control items-center gap-2 rounded-md px-2.5 text-base text-text hover:bg-surface-sunken data-popup-open:bg-surface-sunken";
const POPUP =
  "min-w-56 border border-border-default bg-surface-raised p-[5px] text-text shadow-overlay outline-none";
const ITEM =
  "flex min-h-control cursor-default items-center justify-between gap-3 rounded-sm px-[11px] py-1.5 text-base outline-none data-disabled:text-muted data-highlighted:bg-surface-sunken";

function Items({ items }: { items: readonly MenuItem[] }) {
  const baseId = useId();
  return items.map((item, index) =>
    item.children === undefined ? (
      <Base.Item
        key={item.label}
        disabled={item.disabled}
        onClick={item.onSelect}
        aria-describedby={item.description === undefined ? undefined : `${baseId}-${String(index)}`}
        className={clsx(ITEM, item.danger === true && "text-danger data-disabled:text-muted")}
      >
        {item.description === undefined ? (
          item.label
        ) : (
          <span className="flex flex-col">
            {item.label}
            <span id={`${baseId}-${String(index)}`} aria-hidden="true" className="text-sm">
              {item.description}
            </span>
          </span>
        )}
      </Base.Item>
    ) : (
      <Base.SubmenuRoot key={item.label}>
        <Base.SubmenuTrigger disabled={item.disabled} className={ITEM}>
          {item.label}
          <Icon icon={ChevronRight} name="chevron-right" />
        </Base.SubmenuTrigger>
        <Base.Portal>
          <Base.Positioner sideOffset={4} className="z-30">
            <Base.Popup className={POPUP}>
              <Items items={item.children} />
            </Base.Popup>
          </Base.Positioner>
        </Base.Portal>
      </Base.SubmenuRoot>
    ),
  );
}

/**
 * A menu button: `trigger` is the button's content, `label` its accessible name. Open state may be
 * controlled; `finalFocus` is where focus goes when the menu closes (the trigger by default).
 */
export function Menu({
  label,
  trigger,
  items,
  open,
  onOpenChange,
  triggerClassName,
  triggerTabIndex,
  finalFocus,
  align = "end",
  triggerId,
}: {
  label: string;
  trigger: ReactNode;
  items: readonly MenuItem[];
  /** The DOM id of the trigger button. */
  triggerId?: string;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  triggerClassName?: string;
  triggerTabIndex?: number;
  /** Where focus goes when the menu closes; the trigger when it returns `true` or is absent. */
  finalFocus?: () => HTMLElement | boolean | null;
  align?: "start" | "end";
}) {
  return (
    <Base.Root
      {...(open === undefined ? {} : { open })}
      {...(onOpenChange === undefined
        ? {}
        : {
            onOpenChange: (next: boolean) => {
              onOpenChange(next);
            },
          })}
    >
      <Base.Trigger
        id={triggerId}
        aria-label={label}
        tabIndex={triggerTabIndex}
        className={triggerClassName ?? TRIGGER}
      >
        {trigger}
      </Base.Trigger>
      <Base.Portal>
        <Base.Positioner sideOffset={4} align={align} className="z-20">
          <Base.Popup
            className={POPUP}
            {...(finalFocus === undefined ? {} : { finalFocus: () => finalFocus() })}
          >
            <Items items={items} />
          </Base.Popup>
        </Base.Positioner>
      </Base.Portal>
    </Base.Root>
  );
}

export interface RadioMenuGroup {
  label: string;
  items: readonly { value: string; label: string }[];
}

/**
 * A menu of radio items in labelled groups: the checked item is `value`. The group labels are not
 * interactive. `restoreFocus` false leaves focus where the choice moved it.
 */
export function RadioMenu({
  label,
  trigger,
  groups,
  value,
  onValueChange,
  triggerClassName,
  restoreFocus,
}: {
  label: string;
  trigger: ReactNode;
  groups: readonly RadioMenuGroup[];
  value: string;
  onValueChange: (value: string) => void;
  triggerClassName?: string;
  restoreFocus?: () => boolean;
}) {
  return (
    <Base.Root>
      <Base.Trigger aria-label={label} className={clsx(triggerClassName ?? TRIGGER)}>
        {trigger}
      </Base.Trigger>
      <Base.Portal>
        <Base.Positioner sideOffset={4} align="start" className="z-20">
          <Base.Popup
            className={POPUP}
            {...(restoreFocus === undefined ? {} : { finalFocus: () => restoreFocus() })}
          >
            {groups.map((group) => (
              <Base.Group key={group.label} className="py-1">
                <Base.GroupLabel className="px-[11px] py-1 text-xs font-medium text-muted">
                  {group.label}
                </Base.GroupLabel>
                <Base.RadioGroup
                  value={value}
                  onValueChange={(next: unknown) => {
                    if (typeof next === "string") onValueChange(next);
                  }}
                >
                  {group.items.map((item) => (
                    <Base.RadioItem
                      key={item.value}
                      value={item.value}
                      closeOnClick
                      className={clsx(ITEM, "pl-2")}
                    >
                      <span className="flex items-center gap-2">
                        <span className="inline-flex size-4 items-center justify-center">
                          <Base.RadioItemIndicator>
                            <Icon icon={Check} name="check" />
                          </Base.RadioItemIndicator>
                        </span>
                        {item.label}
                      </span>
                    </Base.RadioItem>
                  ))}
                </Base.RadioGroup>
              </Base.Group>
            ))}
          </Base.Popup>
        </Base.Positioner>
      </Base.Portal>
    </Base.Root>
  );
}
