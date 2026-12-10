import { Combobox as Base } from "@base-ui/react/combobox";
import { useId } from "react";

export interface ComboboxOption {
  value: string;
  label: string;
}

/** A labelled text input that filters a list of options and picks one. */
export function Combobox({
  label,
  options,
  value,
  onValueChange,
  placeholder,
}: {
  label: string;
  options: readonly ComboboxOption[];
  value: ComboboxOption | null;
  onValueChange: (value: ComboboxOption | null) => void;
  placeholder?: string;
}) {
  const id = useId();
  return (
    <Base.Root
      items={options}
      value={value}
      itemToStringLabel={(item: ComboboxOption) => item.label}
      onValueChange={(next: ComboboxOption | null) => {
        onValueChange(next);
      }}
    >
      <div className="flex flex-col gap-1">
        <label htmlFor={id} className="text-base font-medium text-text">
          {label}
        </label>
        <Base.Input
          id={id}
          placeholder={placeholder}
          className="h-8 rounded-md border border-border-strong bg-surface px-2.5 text-base text-text"
        />
      </div>
      <Base.Portal>
        <Base.Positioner sideOffset={4} className="z-20">
          <Base.Popup className="min-w-(--anchor-width) rounded-lg border border-border-default bg-surface-raised py-1 text-text shadow-overlay">
            <Base.List>
              {(item: ComboboxOption) => (
                <Base.Item
                  key={item.value}
                  value={item}
                  className="cursor-default px-2.5 py-1.5 text-base data-highlighted:bg-accent-subtle"
                >
                  {item.label}
                </Base.Item>
              )}
            </Base.List>
          </Base.Popup>
        </Base.Positioner>
      </Base.Portal>
    </Base.Root>
  );
}
