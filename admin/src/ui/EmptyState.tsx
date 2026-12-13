import type { ReactNode } from "react";

/**
 * An empty or error state: the drawing, then the heading, the description and the action, in a
 * centred column with no card (admin-visual.md 8.2).
 */
export function EmptyState({
  drawing,
  heading,
  children,
}: {
  drawing: ReactNode;
  heading: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="flex flex-col items-center gap-5 py-10 text-center">
      <div className="w-full max-w-[460px] [&>svg]:w-full">{drawing}</div>
      <div className="flex flex-col items-center gap-3">
        {heading}
        {children}
      </div>
    </div>
  );
}
