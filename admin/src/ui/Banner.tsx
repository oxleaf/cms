import { clsx } from "clsx";
import type { ReactNode } from "react";

/** A message above a screen's content, with its actions. */
export function Banner({
  tone = "info",
  children,
}: {
  tone?: "info" | "warning" | "danger";
  children: ReactNode;
}) {
  return (
    <div
      role={tone === "danger" ? "alert" : "status"}
      className={clsx(
        "flex items-center gap-3 rounded-lg border px-3 py-2 text-base text-text",
        tone === "info" && "border-border-default bg-accent-subtle",
        tone === "warning" && "border-warning bg-warning-subtle",
        tone === "danger" && "border-danger bg-danger-subtle",
      )}
    >
      {children}
    </div>
  );
}
