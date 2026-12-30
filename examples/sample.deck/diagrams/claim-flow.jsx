// The claim's path after the pilot: where the days go, and who signs.
const BOX_W = 250;
const BOX_H = 120;
const TOP = 70;

export default function ClaimFlow({ tokens }) {
  return (
    <svg viewBox="0 0 1100 330">
      <g id="intake" anchor="Intake">
        <rect x={20} y={TOP} width={BOX_W} height={BOX_H} rx={12} fill={tokens.accent} />
        <text id="intake-label" x={20 + BOX_W / 2} y={TOP + 52} textAnchor="middle" fontSize={26} fontWeight="bold" fill={tokens.background}>Intake</text>
        <text id="intake-days" x={20 + BOX_W / 2} y={TOP + 88} textAnchor="middle" fontSize={20} fill={tokens.background}>Same day</text>
      </g>
      <g id="assess" anchor="Assessment lane">
        <rect x={420} y={TOP} width={BOX_W} height={BOX_H} rx={12} fill="none" stroke={tokens.structure} strokeWidth={2} />
        <text id="assess-label" x={420 + BOX_W / 2} y={TOP + 52} textAnchor="middle" fontSize={26} fontWeight="bold">Assessment</text>
        <text id="assess-days" x={420 + BOX_W / 2} y={TOP + 88} textAnchor="middle" fontSize={20}>Two days</text>
      </g>
      <g id="pay" anchor="Payment">
        <ellipse cx={945} cy={TOP + BOX_H / 2} rx={125} ry={60} fill={tokens.series2} />
        <text id="pay-label" x={945} y={TOP + 68} textAnchor="middle" fontSize={26} fontWeight="bold">Payment</text>
      </g>
      <g id="handoffs" anchor="Hand-offs">
        <line x1={270} y1={TOP + BOX_H / 2} x2={414} y2={TOP + BOX_H / 2} stroke={tokens.muted} strokeWidth={3} markerEnd="arrow" />
        <line x1={670} y1={TOP + BOX_H / 2} x2={814} y2={TOP + BOX_H / 2} stroke={tokens.muted} strokeWidth={3} markerEnd="arrow" />
        <path d="M 545 190 C 545 270 145 270 145 196" fill="none" stroke={tokens.muted} strokeWidth={2} strokeDasharray="6 4" markerEnd="arrow" />
        <text id="rework-label" x={345} y={300} textAnchor="middle" fontSize={18} fill={tokens.muted}>Returned for missing documents</text>
      </g>
    </svg>
  );
}
