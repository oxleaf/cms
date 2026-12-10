import type { ReactNode } from "react";

/** An error in place of content, announced as an alert. */
export function InlineError({ children }: { children: ReactNode }) {
  return (
    <div role="alert" className="text-base text-danger">
      {children}
    </div>
  );
}
