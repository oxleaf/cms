import { clsx } from "clsx";

/** A placeholder block that keeps the layout of content that is still loading. */
export function Skeleton({ className }: { className?: string }) {
  return <div aria-hidden="true" className={clsx("rounded-md bg-surface-sunken", className)} />;
}
