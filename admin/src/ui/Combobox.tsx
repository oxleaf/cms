import { Combobox as Base } from "@base-ui/react/combobox";
import { useId, useRef, type ReactNode, type Ref } from "react";
import { FIELD } from "./field";

export interface ComboboxOption {
  value: string;
  label: string;
  /** Muted text after the label, part of the option's name (a path). */
  detail?: string;
}

/**
 * A labelled text input that filters a list of options and picks one. With `onInputValueChange`
 * the caller filters (or loads) the options itself and the list shows them as given.
 */
export function Combobox({
  label,
  options,
  value,
  onValueChange,
  placeholder,
  onInputValueChange,
  emptyText,
  busy = false,
  inputRef,
}: {
  label: string;
  options: readonly ComboboxOption[];
  value: ComboboxOption | null;
  onValueChange: (value: ComboboxOption | null) => void;
  placeholder?: string;
  onInputValueChange?: (text: string) => void;
  /** Shown when no option matches. Tab moves from the input to a button in it. */
  emptyText?: ReactNode;
  /** The options are loading. */
  busy?: boolean;
  /** The text input, for a caller that moves the focus to it. */
  inputRef?: Ref<HTMLInputElement>;
}) {
  const id = useId();
  const emptyRef = useRef<HTMLDivElement>(null);
  return (
    <Base.Root
      items={options}
      value={value}
      autoHighlight
      itemToStringLabel={(item: ComboboxOption) => item.label}
      isItemEqualToValue={(item: ComboboxOption, current: ComboboxOption) =>
        item.value === current.value
      }
      onValueChange={(next: ComboboxOption | null) => {
        onValueChange(next);
      }}
      {...(onInputValueChange === undefined
        ? {}
        : {
            filter: null,
            onInputValueChange: (text: string) => {
              onInputValueChange(text);
            },
          })}
    >
      <div className="flex flex-col gap-[7px]">
        <label htmlFor={id} className="text-base font-medium text-text">
          {label}
        </label>
        <Base.Input
          ref={inputRef}
          id={id}
          placeholder={placeholder}
          onKeyDown={(event) => {
            // The popup is a portal: without this, Tab skips it and closes it.
            const button = emptyRef.current?.querySelector("button");
            if (event.key !== "Tab" || event.shiftKey || !button) return;
            event.preventDefault();
            button.focus();
          }}
          className={`${FIELD} h-field`}
        />
      </div>
      <Base.Portal>
        <Base.Positioner sideOffset={4} className="z-50">
          <Base.Popup
            aria-busy={busy ? true : undefined}
            className="max-h-72 min-w-(--anchor-width) overflow-y-auto border border-border-default bg-surface-raised p-[5px] text-text shadow-overlay"
          >
            {emptyText === undefined ? null : (
              <Base.Empty
                ref={emptyRef}
                onKeyDown={(event) => {
                  // The button goes away with the popup: leave from the input, so the focus stays.
                  if (event.key === "Escape" || (event.key === "Tab" && !event.shiftKey)) {
                    document.getElementById(id)?.focus();
                  }
                }}
                className="px-2.5 py-1.5 text-base text-muted empty:hidden"
              >
                {emptyText}
              </Base.Empty>
            )}
            <Base.List>
              {(item: ComboboxOption) => (
                <Base.Item
                  key={item.value}
                  value={item}
                  className="flex min-h-control cursor-default items-center gap-2 rounded-sm px-2.5 py-1.5 text-base data-highlighted:bg-surface-sunken"
                >
                  <span>{item.label}</span>
                  {item.detail === undefined ? null : (
                    <span className="text-sm text-muted">{item.detail}</span>
                  )}
                </Base.Item>
              )}
            </Base.List>
          </Base.Popup>
        </Base.Positioner>
      </Base.Portal>
    </Base.Root>
  );
}
