import { Tabs as Base } from "@base-ui/react/tabs";
import type { ReactNode } from "react";

export interface Tab<V extends string> {
  value: V;
  label: string;
  panel: ReactNode;
}

/** Tabs with their panels. */
export function Tabs<V extends string>({
  label,
  value,
  tabs,
  onValueChange,
}: {
  label: string;
  value: V;
  tabs: readonly Tab<V>[];
  onValueChange: (value: V) => void;
}) {
  return (
    <Base.Root
      value={value}
      onValueChange={(next) => {
        const tab = tabs.find((candidate) => candidate.value === next);
        if (tab !== undefined) onValueChange(tab.value);
      }}
    >
      <Base.List aria-label={label} className="flex gap-4 border-b border-border-default">
        {tabs.map((tab) => (
          <Base.Tab
            key={tab.value}
            value={tab.value}
            className="h-9 border-b-2 border-transparent text-base text-muted data-active:border-accent data-active:text-text"
          >
            {tab.label}
          </Base.Tab>
        ))}
      </Base.List>
      {tabs.map((tab) => (
        <Base.Panel key={tab.value} value={tab.value} className="pt-4">
          {tab.panel}
        </Base.Panel>
      ))}
    </Base.Root>
  );
}
