import type { ReactNode } from "react";

/** A raised surface for a section of content. */
export function Card({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div className={`border border-border-default bg-surface p-5 ${className ?? ""}`}>
      {children}
    </div>
  );
}
