import type { ReactNode } from "react";

/** A raised surface for a section of content. */
export function Card({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div
      className={`rounded-lg border border-border-default bg-surface p-6 shadow-raised ${className ?? ""}`}
    >
      {children}
    </div>
  );
}
