import { clsx } from "clsx";
import type { ReactNode } from "react";

export type Tone = "neutral" | "success" | "warning" | "danger";

const TONES: Record<Tone, string> = {
  neutral: "bg-surface-sunken text-muted",
  success: "bg-success-subtle text-success",
  warning: "bg-warning-subtle text-warning",
  danger: "bg-danger-subtle text-danger",
};

/** A small label in a tone; the text carries the meaning, the colour repeats it. */
export function ToneBadge({ tone, children }: { tone: string; children: ReactNode }) {
  const known: Tone = tone in TONES ? (tone as Tone) : "neutral";
  return (
    <span
      data-tone={known}
      className={clsx(
        "inline-flex h-5 items-center rounded-sm px-1.5 text-xs font-medium",
        TONES[known],
      )}
    >
      {children}
    </span>
  );
}
