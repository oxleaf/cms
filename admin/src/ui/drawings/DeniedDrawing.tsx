import {
  BlueprintGrid,
  COS30,
  Drawing,
  RegistrationMarks,
  StatusDimension,
  num,
  type DrawingProps,
} from "./shared";

/** A point on the panel's 220 × 250 face, from its top-left corner, in drawing coordinates. */
function onFace(x: number, y: number): string {
  return `${num(222.06 + COS30 * x)} ${num(70 + x / 2 + y)}`;
}

/** The 45° hatch of the face: a line every 16 px down its left edge, clipped to the face. */
const HATCH = Array.from({ length: 29 }, (_, i) => {
  const c = 10 + 16 * i;
  const from = onFace(Math.max(0, c - 250), Math.min(c, 250));
  const to = onFace(Math.min(c, 220), Math.max(0, c - 220));
  return `M${from}L${to}`;
}).join("");

/** The drawing of the permission-denied screen: the panel solid, hatched shut. */
export function DeniedDrawing({ className }: DrawingProps) {
  return (
    <Drawing width={600} height={524} className={className}>
      <BlueprintGrid top={30} height={460} />
      <g className="fill-surface stroke-illustration-line" strokeLinejoin="round">
        <path d="M412.6 430 419.5 426V176L412.6 180Z" />
        <path d="M222.1 70 412.6 180 419.5 176 229 66Z" />
        <path d="M222.1 320 412.6 430V180L222.1 70Z" />
      </g>
      <path d={HATCH} className="stroke-illustration-line" strokeOpacity={0.28} />
      <StatusDimension status="403" />
      <RegistrationMarks x={[69, 521]} y={[2, 513]} />
    </Drawing>
  );
}
