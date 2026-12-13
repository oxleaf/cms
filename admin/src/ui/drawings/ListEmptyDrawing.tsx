import type { ReactNode } from "react";
import { BlueprintGrid, Drawing, RegistrationMarks, type DrawingProps } from "./shared";

/** The content type the drawing shows (admin-visual.md 9.3: fixed to "Article" for the beta). */
const DERIVE = "#[derive(ContentType)]";
const STRUCT = "struct";
const NAME = "Article";
const FIELDS = [
  ["title", "String"],
  ["summary", "String"],
  ["hero", "Asset"],
] as const;

/** The advance of one Geist Mono character at 12 px. */
const CHAR = 7.2;

/**
 * A 240 × 216 panel on the right-facing isometric plane with a 4 px edge, its face at `x, y`.
 * Children draw in the face's own coordinates.
 */
function Panel({ x, y, children }: { x: number; y: number; children: ReactNode }) {
  return (
    <g transform={`matrix(0.866 0.5 0 1 ${String(x)} ${String(y)})`}>
      <g className="stroke-illustration-line" strokeLinejoin="round">
        <path d="M0 0H240L244-4H4Z" className="fill-surface-sunken" />
        <path d="M240 216V0L244-4V212Z" className="fill-border-default" />
      </g>
      <rect width={240} height={216} className="fill-surface" />
      {children}
      <rect x={0.5} y={0.5} width={239} height={215} className="stroke-illustration-line" />
    </g>
  );
}

/** The landing points of the projection lines, one per field. */
function Dots() {
  return (
    <g className="fill-accent">
      {FIELDS.map(([field], i) => (
        <circle key={field} cx={9.5} cy={88 + 36 * i} r={1.5} />
      ))}
    </g>
  );
}

/** The drawing of an empty list panel: the content type's struct projected onto its form. */
export function ListEmptyDrawing({ className }: DrawingProps) {
  return (
    <Drawing width={600} height={539} className={className}>
      <BlueprintGrid top={32} height={460} />
      <Panel x={287.6} y={48}>
        <g className="font-mono" fontSize={12}>
          <text x={18} y={32.3} className="fill-muted">
            {DERIVE}
          </text>
          <text y={56.3}>
            <tspan x={18} className="fill-accent">
              {STRUCT}
            </tspan>
            <tspan x={18 + (STRUCT.length + 1) * CHAR} className="fill-illustration-verdigris">
              {NAME}
            </tspan>
            <tspan x={18 + (STRUCT.length + NAME.length + 2) * CHAR} className="fill-text">
              {"{"}
            </tspan>
          </text>
          {FIELDS.map(([field, type], i) => (
            <text key={field} y={92.3 + 36 * i}>
              <tspan x={18 + 2 * CHAR} className="fill-text">
                {field}
              </tspan>
              <tspan x={18 + (field.length + 2) * CHAR} className="fill-muted">
                {`: ${type},`}
              </tspan>
            </text>
          ))}
          <text x={18} y={196.3} className="fill-text">
            {"}"}
          </text>
        </g>
        <Dots />
      </Panel>
      <path
        d="M109.6 248.3 295.8 140.8M109.6 284.3 295.8 176.8M109.6 320.3 295.8 212.8"
        className="stroke-illustration-line"
        strokeDasharray="3 3"
        strokeDashoffset={1.5}
      />
      <Panel x={101.4} y={155.5}>
        <rect x={18} y={24} width={56} height={4} rx={1} className="fill-muted" />
        <g className="fill-border-strong">
          <rect x={18} y={71} width={40} height={3} rx={1} />
          <rect x={18} y={107} width={40} height={3} rx={1} />
          <rect x={18} y={143} width={28} height={3} rx={1} />
        </g>
        <g className="fill-surface stroke-border-strong">
          <rect x={18.5} y={79.5} width={203} height={17} rx={1} />
          <rect x={18.5} y={115.5} width={203} height={17} rx={1} />
          <rect x={18.5} y={151.5} width={203} height={25} rx={1} />
        </g>
        <path
          d="M27 165 34 157 38 161 41 159 47 165Z"
          className="fill-illustration-verdigris stroke-illustration-verdigris"
          strokeLinejoin="round"
        />
        <rect x={178} y={186} width={44} height={14} rx={1.5} className="fill-accent" />
        <Dots />
      </Panel>
      <RegistrationMarks x={[78.6, 530.6]} y={[2, 527.5]} />
    </Drawing>
  );
}
