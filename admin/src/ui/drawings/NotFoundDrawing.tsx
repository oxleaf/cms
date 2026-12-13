import {
  BlueprintGrid,
  Drawing,
  RegistrationMarks,
  StatusDimension,
  type DrawingProps,
} from "./shared";

/** The drawing of the not-found screen: a ghost panel, only its footprint solid. */
export function NotFoundDrawing({ className }: DrawingProps) {
  return (
    <Drawing width={600} height={524} className={className}>
      <BlueprintGrid top={30} height={460} />
      <g
        className="stroke-illustration-line"
        strokeOpacity={0.45}
        strokeDasharray="4 4"
        strokeDashoffset={2}
      >
        <path d="M222.1 320V70L412.6 180V430Z" />
        <path d="M222.1 70 229 66 419.5 176 412.6 180Z" />
        <path d="M412.6 430V180L419.5 176V426Z" />
      </g>
      <path d="M222.1 320 412.6 430" className="stroke-illustration-line" strokeLinecap="square" />
      <StatusDimension status="404" />
      <RegistrationMarks x={[69, 521]} y={[2, 513]} />
    </Drawing>
  );
}
