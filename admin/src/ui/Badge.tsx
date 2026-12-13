import type { ReactNode } from "react";

/** A small neutral label, such as "Agent" or "Live". */
export function Badge({ children }: { children: ReactNode }) {
  return (
    <span className="inline-flex h-5 items-center rounded-sm bg-surface-sunken px-1.5 text-xs font-medium text-muted">
      {children}
    </span>
  );
}
