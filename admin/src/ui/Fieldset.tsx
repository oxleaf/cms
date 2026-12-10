import type { ReactNode } from "react";

/** A group of controls with its legend. */
export function Fieldset({ legend, children }: { legend: string; children: ReactNode }) {
  return (
    <fieldset className="flex flex-col gap-3">
      <legend className="mb-1 text-base font-medium text-text">{legend}</legend>
      {children}
    </fieldset>
  );
}
