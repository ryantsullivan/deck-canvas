// How a claim travels after the change: three lanes, with the one human decision in the accent colour.
const W = 190;
const H = 74;

export default function ClaimPath({ tokens }) {
  return (
    <svg viewBox="0 0 1213 400">
      <g id="lane-customer" anchor="Customer lane">
        <rect x={0} y={2} width={1213} height={124} rx={6} fill="none" stroke={tokens.series4} strokeWidth={1.5} />
        <text id="lane-customer-label" x={20} y={70} fontSize={20} fontWeight="bold">Customer</text>
      </g>
      <g id="lane-automatic" anchor="Automatic lane">
        <rect x={0} y={132} width={1213} height={124} rx={6} fill="none" stroke={tokens.series4} strokeWidth={1.5} />
        <text id="lane-automatic-label" x={20} y={200} fontSize={20} fontWeight="bold">Automatic</text>
      </g>
      <g id="lane-assessor" anchor="Assessor lane">
        <rect x={0} y={262} width={1213} height={124} rx={6} fill="none" stroke={tokens.series4} strokeWidth={1.5} />
        <text id="lane-assessor-label" x={20} y={330} fontSize={20} fontWeight="bold">Assessor</text>
      </g>
      <g id="send" anchor="Send the claim">
        <rect x={165} y={27} width={W} height={H} rx={8} fill={tokens.background} stroke={tokens.structure} strokeWidth={2} />
        <text id="send-label" x={260} y={59} textAnchor="middle" fontSize={19} fontWeight="bold">Send the claim</text>
        <text id="send-time" x={260} y={84} textAnchor="middle" fontSize={17}>From a phone</text>
      </g>
      <g id="check" anchor="Check documents">
        <rect x={385} y={157} width={W} height={H} rx={8} fill={tokens.series2} />
        <text id="check-label" x={480} y={189} textAnchor="middle" fontSize={19} fontWeight="bold">Check documents</text>
        <text id="check-time" x={480} y={214} textAnchor="middle" fontSize={17}>Within minutes</text>
      </g>
      <g id="sort" anchor="Sort by kind">
        <rect x={605} y={157} width={W} height={H} rx={8} fill={tokens.series2} />
        <text id="sort-label" x={700} y={189} textAnchor="middle" fontSize={19} fontWeight="bold">Sort by kind</text>
        <text id="sort-time" x={700} y={214} textAnchor="middle" fontSize={17}>Within minutes</text>
      </g>
      <g id="decide" anchor="Decide">
        <rect x={605} y={287} width={W} height={H} rx={8} fill={tokens.accent} />
        <text id="decide-label" x={700} y={319} textAnchor="middle" fontSize={19} fontWeight="bold" fill={tokens.background}>Decide</text>
        <text id="decide-time" x={700} y={344} textAnchor="middle" fontSize={17} fill={tokens.background}>Day one</text>
      </g>
      <g id="pay" anchor="Pay">
        <rect x={825} y={157} width={W} height={H} rx={8} fill={tokens.series2} />
        <text id="pay-label" x={920} y={189} textAnchor="middle" fontSize={19} fontWeight="bold">Pay</text>
        <text id="pay-time" x={920} y={214} textAnchor="middle" fontSize={17}>Day two</text>
      </g>
      <g id="paid" anchor="Get the money">
        <rect x={1005} y={27} width={W} height={H} rx={8} fill={tokens.background} stroke={tokens.structure} strokeWidth={2} />
        <text id="paid-label" x={1100} y={59} textAnchor="middle" fontSize={19} fontWeight="bold">Get the money</text>
        <text id="paid-time" x={1100} y={84} textAnchor="middle" fontSize={17}>Day two</text>
      </g>
      <g id="handoffs" anchor="Hand-offs">
        <path d="M 260 101 L 260 194 L 379 194" fill="none" stroke={tokens.muted} strokeWidth={2} markerEnd="arrow" />
        <path d="M 575 194 L 599 194" fill="none" stroke={tokens.muted} strokeWidth={2} markerEnd="arrow" />
        <path d="M 700 231 L 700 281" fill="none" stroke={tokens.muted} strokeWidth={2} markerEnd="arrow" />
        <path d="M 795 324 L 920 324 L 920 237" fill="none" stroke={tokens.muted} strokeWidth={2} markerEnd="arrow" />
        <path d="M 1015 194 L 1100 194 L 1100 107" fill="none" stroke={tokens.muted} strokeWidth={2} markerEnd="arrow" />
        <path d="M 480 157 L 480 64 L 361 64" fill="none" stroke={tokens.muted} strokeWidth={2} strokeDasharray="6 4" markerEnd="arrow" />
        <text id="missing-label" x={496} y={70} fontSize={17} fill={tokens.muted}>Something missing: asked the same day</text>
      </g>
    </svg>
  );
}
