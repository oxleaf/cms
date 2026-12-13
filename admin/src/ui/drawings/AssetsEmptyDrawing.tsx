import {
  BlueprintGrid,
  DimensionLabel,
  Drawing,
  RegistrationMarks,
  type DrawingProps,
} from "./shared";

/** A 5 px thick sheet, moved down `dy`: its left and right edges and its top face. */
function Sheet({ dy }: { dy: number }) {
  return (
    <g
      transform={`translate(0 ${String(dy)})`}
      className="stroke-illustration-line"
      strokeOpacity={0.62}
      strokeLinejoin="round"
    >
      <path d="M132.1 130 322.6 240V235L132.1 125Z" className="fill-surface-sunken" />
      <path d="M452.5 165 322.6 240V235L452.5 160Z" className="fill-border-default" />
      <path d="M262 50 452.5 160 322.6 235 132.1 125Z" className="fill-surface" />
    </g>
  );
}

/** The drawing of the asset library's empty folder: a document, a video and an image sheet. */
export function AssetsEmptyDrawing({ className }: DrawingProps) {
  return (
    <Drawing width={600} height={428} className={className}>
      <BlueprintGrid top={37} height={400} faint />
      <g className="stroke-illustration-line" strokeLinejoin="round">
        <path
          d="M132.1 125V246M322.6 235V356M452.5 160V281"
          strokeOpacity={0.38}
          strokeDasharray="3 3"
          strokeDashoffset={1.5}
        />
        <path
          d="M124.3 250.5 98.3 265.5M314.8 360.5 288.9 375.5M106.1 261 183.9 305.9M218.9 326.1 296.6 371M105 256.9l2.2 8.2M295.5 366.9l2.2 8.2M330.4 360.5l26 15M460.3 285.5l26 15M348.6 371l47.5-27.4M431.1 323.4l47.4-27.4M344.5 369.9l8.2 2.2M474.4 294.9l8.2 2.2"
          strokeOpacity={0.5}
        />
      </g>
      <DimensionLabel x={192.9} y={303.6} angle={30} value="2400" />
      <DimensionLabel x={399.5} y={334.1} angle={-30} value="1600" />
      <Sheet dy={116} />
      <path
        d="M171.9 240 294.9 311M182.3 234 305.3 305M192.7 228 268.9 272"
        className="stroke-illustration-line"
        strokeOpacity={0.5}
      />
      <Sheet dy={58} />
      <path
        d="M222.1 227 249.8 211 260.2 233Z"
        className="fill-accent stroke-accent"
        fillOpacity={0.12}
        strokeOpacity={0.95}
      />
      <Sheet dy={0} />
      <g strokeLinejoin="round">
        <path
          d="M262 62 431.7 160 322.6 223 152.9 125Z"
          className="stroke-illustration-line"
          strokeOpacity={0.3}
        />
        <path
          d="M170.2 125 279.3 122 275.9 158 327.8 162 322.6 213Z"
          className="fill-illustration-verdigris stroke-illustration-verdigris"
          fillOpacity={0.14}
        />
      </g>
      <ellipse
        cx={362.5}
        cy={154}
        rx={20.8}
        ry={12}
        className="fill-accent stroke-accent"
        fillOpacity={0.12}
      />
      <RegistrationMarks x={[84, 492]} y={[2, 416]} />
    </Drawing>
  );
}
