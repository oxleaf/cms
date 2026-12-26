import type { LucideIcon } from "lucide-react";

/**
 * An icon of `lucide-react`, 16 or 20 px. Decorative (`aria-hidden`) unless it has a label.
 * `name` becomes `data-icon`, so a test can tell icon shapes apart.
 */
export function Icon({
  icon: Glyph,
  name,
  size = 16,
  label,
  filled = false,
}: {
  icon: LucideIcon;
  name: string;
  size?: 16 | 20;
  label?: string;
  filled?: boolean;
}) {
  return (
    <Glyph
      data-icon={name}
      width={size}
      height={size}
      strokeWidth={1.8}
      fill={filled ? "currentColor" : "none"}
      aria-hidden={label === undefined ? true : undefined}
      aria-label={label}
      role={label === undefined ? undefined : "img"}
      focusable="false"
    />
  );
}
