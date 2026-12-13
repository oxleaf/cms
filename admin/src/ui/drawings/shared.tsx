// The parts the drawings share (admin-visual.md 9): the root `<svg>`, the fading blueprint grid,
// the registration marks and the ground dimensions.
import { clsx } from "clsx";
import { useId, type ReactNode } from "react";

/** The props of a drawing: `className` adds to the default `h-auto max-w-full`. */
export type DrawingProps = { className?: string };

/** cos 30°: how far a face on an isometric plane is foreshortened horizontally. */
export const COS30 = Math.sqrt(3) / 2;

/** A coordinate rounded to one decimal, as SVG path text. */
export function num(value: number): string {
  return String(Math.round(value * 10) / 10);
}

/** The root of a drawing: decorative, at its natural size, shrinking with its container. */
export function Drawing({
  width,
  height,
  className,
  children,
}: DrawingProps & { width: number; height: number; children: ReactNode }) {
  return (
    <svg
      aria-hidden="true"
      focusable="false"
      width={width}
      height={height}
      viewBox={`0 0 ${String(width)} ${String(height)}`}
      fill="none"
      className={clsx("h-auto max-w-full", className)}
    >
      {children}
    </svg>
  );
}

/**
 * The blueprint grid: 24 px squares of hairlines over the drawing's width, from `top` down
 * `height`, faded radially to transparent. `faint` is the lighter grid behind the asset sheets.
 */
export function BlueprintGrid({
  top,
  height,
  width = 600,
  faint = false,
}: {
  top: number;
  height: number;
  width?: number;
  faint?: boolean;
}) {
  const id = useId().replace(/[^\w-]/g, "");
  const bottom = top + height;
  const lines: string[] = [];
  for (let x = 24; x < width; x += 24) lines.push(`M${String(x)} ${String(top)}V${String(bottom)}`);
  for (let y = top + 24; y < bottom; y += 24) lines.push(`M0 ${String(y)}H${String(width)}`);
  // The grid is opaque inside `start`, fades to 1 - offset at the middle stop and is gone at 0.95.
  const start = faint ? 0.05 : 0.1;
  return (
    <>
      <defs>
        <radialGradient id={`${id}-fade`}>
          <stop offset={start} />
          <stop offset={start + 0.5} stopOpacity={0.5 - start} />
          <stop offset={0.95} stopOpacity={0} />
        </radialGradient>
        <mask id={`${id}-mask`} style={{ maskType: "alpha" }}>
          <rect y={top} width={width} height={height} fill={`url(#${id}-fade)`} />
        </mask>
      </defs>
      <path
        d={lines.join("")}
        mask={`url(#${id}-mask)`}
        className="stroke-border-default"
        strokeOpacity={faint ? 0.5 : undefined}
      />
    </>
  );
}

/** Four 9 × 9 px crosshair registration marks; `x` and `y` give their top-left corners. */
export function RegistrationMarks({ x, y }: { x: [number, number]; y: [number, number] }) {
  const d = x
    .flatMap((left) =>
      y.map((top) => `M${num(left + 4.5)} ${num(top)}v9M${num(left)} ${num(top + 4.5)}h9`),
    )
    .join("");
  return <path d={d} className="stroke-border-strong" />;
}

/** The value of a ground dimension line: Medium, muted, rotated along its line. */
export function DimensionLabel({
  x,
  y,
  angle,
  value,
}: {
  x: number;
  y: number;
  angle: number;
  value: string;
}) {
  return (
    <text
      transform={`translate(${num(x)} ${num(y)}) rotate(${String(angle)})`}
      y={10}
      fontSize={10}
      letterSpacing="0.03em"
      className="fill-muted font-sans font-medium"
    >
      {value}
    </text>
  );
}

/**
 * The ground dimension under the panel of the error drawings: dotted extension lines, the
 * dimension line with slanted ticks and the HTTP status as its value.
 */
export function StatusDimension({ status }: { status: string }) {
  return (
    <>
      <path
        d="M215.1 324 180.5 344M405.7 434 371 454"
        className="stroke-illustration-line"
        strokeOpacity={0.35}
        strokeDasharray="2 3"
        strokeDashoffset={1}
      />
      <path
        d="M187.4 340 267.7 386.3M297.7 403.7 377.9 450M187.8 333.5l8 8M378.3 443.5l8 8"
        className="stroke-illustration-line"
        strokeOpacity={0.6}
      />
      <DimensionLabel x={277.3} y={384.4} angle={30} value={status} />
    </>
  );
}
