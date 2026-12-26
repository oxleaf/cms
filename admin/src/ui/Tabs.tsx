import { Tabs as Base } from "@base-ui/react/tabs";
import { useState, type ReactNode } from "react";

export interface Tab<V extends string> {
  value: V;
  label: string;
  panel: ReactNode;
  /** The accessible name when it says more than the label ("SEO, 1 problem"). */
  name?: string;
  /** A small count after the label. */
  badge?: ReactNode;
}

/**
 * Tabs with their panels. With `keepVisited` a panel stays mounted, hidden, once it was selected, so
 * a form in it keeps its edits.
 */
export function Tabs<V extends string>({
  label,
  value,
  tabs,
  onValueChange,
  keepVisited = false,
}: {
  label: string;
  value: V;
  tabs: readonly Tab<V>[];
  onValueChange: (value: V) => void;
  keepVisited?: boolean;
}) {
  const [visited, setVisited] = useState<readonly V[]>([value]);
  if (!visited.includes(value)) setVisited([...visited, value]);
  return (
    <Base.Root
      value={value}
      onValueChange={(next) => {
        const tab = tabs.find((candidate) => candidate.value === next);
        if (tab !== undefined) onValueChange(tab.value);
      }}
    >
      <Base.List
        aria-label={label}
        className="flex gap-6.5 border-b border-border-default max-md:gap-5"
      >
        {tabs.map((tab) => (
          <Base.Tab
            key={tab.value}
            value={tab.value}
            aria-label={tab.name}
            className="-mb-px inline-flex h-13 items-center gap-1.5 border-b-2 border-transparent text-base text-muted max-md:h-11.5 transition-colors duration-(--duration-fast) hover:text-text data-active:border-accent data-active:font-semibold data-active:text-text"
          >
            {tab.label}
            {/* A space keeps the label and the count apart in the tab's visible text, which its
                name ("SEO, 1 problem") holds. */}
            {tab.badge === undefined || tab.badge === null ? null : " "}
            {tab.badge === undefined || tab.badge === null ? null : (
              <span
                aria-hidden="true"
                className="rounded-sm bg-danger-subtle px-1.5 text-xs font-medium text-danger"
              >
                {tab.badge}
              </span>
            )}
          </Base.Tab>
        ))}
      </Base.List>
      {tabs.map((tab) => (
        <Base.Panel
          key={tab.value}
          value={tab.value}
          keepMounted={keepVisited && visited.includes(tab.value)}
          className="pt-4"
        >
          {tab.panel}
        </Base.Panel>
      ))}
    </Base.Root>
  );
}
