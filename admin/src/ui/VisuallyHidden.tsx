import type { CSSProperties, ReactNode } from "react";

/**
 * Tailwind's `sr-only` rules, also inline, so the text is hidden where the stylesheet is not loaded
 * (the component tests measure it).
 */
const HIDDEN: CSSProperties = {
  position: "absolute",
  width: "1px",
  height: "1px",
  padding: 0,
  margin: "-1px",
  overflow: "hidden",
  clipPath: "inset(50%)",
  whiteSpace: "nowrap",
  borderWidth: 0,
};

/** Text for assistive technology only. */
export function VisuallyHidden({ children, id }: { children: ReactNode; id?: string }) {
  return (
    <span id={id} className="sr-only" style={HIDDEN}>
      {children}
    </span>
  );
}
