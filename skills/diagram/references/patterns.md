# Diagram patterns

All on 100 units to the inch. Change the words, the count and the `const` values; keep one part per
thing, with its label inside.

## Swimlane

Who does each step. Lanes are the roles, time runs left to right, and an arrow across lanes is a
hand-off, which is usually the point of the slide.

```jsx
const LANE_H = 140;
const LABEL_W = 150;
const BOX_W = 170;
const BOX_H = 70;
const A = 35;
const B = 175;
const C = 315;

export default function Claims({ tokens }) {
  return (
    <svg viewBox="0 0 1213 430">
      <g id="lane-customer" anchor="Customer lane">
        <line x1={0} y1={LANE_H} x2={1213} y2={LANE_H} stroke={tokens.muted} strokeWidth={1} />
        <text id="lane-customer-label" x={0} y={76} fontSize={18} fontWeight="bold">Customer</text>
      </g>
      <g id="lane-intake" anchor="Intake lane">
        <line x1={0} y1={LANE_H * 2} x2={1213} y2={LANE_H * 2} stroke={tokens.muted} strokeWidth={1} />
        <text id="lane-intake-label" x={0} y={216} fontSize={18} fontWeight="bold">Intake team</text>
      </g>
      <g id="lane-adjuster" anchor="Adjuster lane">
        <text id="lane-adjuster-label" x={0} y={356} fontSize={18} fontWeight="bold">Adjuster</text>
      </g>
      <g id="report" anchor="Report the claim">
        <rect x={LABEL_W} y={A} width={BOX_W} height={BOX_H} rx={6} fill="none" stroke={tokens.structure} strokeWidth={2} />
        <text id="report-label" x={LABEL_W + BOX_W / 2} y={A + 41} textAnchor="middle" fontSize={17}>Report claim</text>
      </g>
      <g id="check" anchor="Check the documents">
        <rect x={420} y={B} width={BOX_W} height={BOX_H} rx={6} fill={tokens.accent} />
        <text id="check-label" x={420 + BOX_W / 2} y={B + 41} textAnchor="middle" fontSize={17} fontWeight="bold" fill={tokens.background}>Check papers</text>
      </g>
      <g id="assess" anchor="Assess the claim">
        <rect x={690} y={C} width={BOX_W} height={BOX_H} rx={6} fill="none" stroke={tokens.structure} strokeWidth={2} />
        <text id="assess-label" x={690 + BOX_W / 2} y={C + 41} textAnchor="middle" fontSize={17}>Assess claim</text>
      </g>
      <g id="to-check" anchor="Report to check">
        <polyline points="320,70 505,70 505,169" fill="none" stroke={tokens.muted} strokeWidth={2} markerEnd="arrow" />
      </g>
      <g id="to-assess" anchor="Check to assess">
        <polyline points="590,210 775,210 775,309" fill="none" stroke={tokens.muted} strokeWidth={2} markerEnd="arrow" />
      </g>
    </svg>
  );
}
```

## 2x2

Two questions that matter, one per axis. The items are dots with labels; the quadrant the title is
about gets a quiet outline.

```jsx
const L = 330;
const T = 20;
const W = 560;
const H = 400;

export default function Priorities({ tokens }) {
  return (
    <svg viewBox="0 0 1213 470">
      <g id="frame" anchor="Axes">
        <rect x={L} y={T} width={W} height={H} fill="none" stroke={tokens.muted} strokeWidth={1} />
        <line x1={L + W / 2} y1={T} x2={L + W / 2} y2={T + H} stroke={tokens.muted} strokeWidth={1} />
        <line x1={L} y1={T + H / 2} x2={L + W} y2={T + H / 2} stroke={tokens.muted} strokeWidth={1} />
        <text id="axis-x" x={L + W / 2} y={T + H + 34} textAnchor="middle" fontSize={17} fill={tokens.muted}>Ease of doing it</text>
        <text id="axis-y" x={L - 20} y={T + H / 2} textAnchor="end" fontSize={17} fill={tokens.muted}>Hours freed</text>
      </g>
      <g id="first" anchor="Do first">
        <rect x={L + W / 2} y={T} width={W / 2} height={H / 2} fill="none" stroke={tokens.accent} strokeWidth={3} />
        <text id="first-label" x={L + W / 2 + 14} y={T + 28} fontSize={17} fontWeight="bold" fill={tokens.accent}>Do first</text>
      </g>
      <g id="intake" anchor="Intake checks">
        <circle cx={L + 370} cy={T + 90} r={9} fill={tokens.accent} />
        <text id="intake-label" x={L + 388} y={T + 96} fontSize={17}>Intake checks</text>
      </g>
      <g id="letters" anchor="Letters">
        <circle cx={L + 340} cy={T + 290} r={9} fill={tokens.structure} />
        <text id="letters-label" x={L + 358} y={T + 296} fontSize={17}>Letters</text>
      </g>
      <g id="fraud" anchor="Fraud review">
        <circle cx={L + 70} cy={T + 130} r={9} fill={tokens.structure} />
        <text id="fraud-label" x={L + 88} y={T + 136} fontSize={17}>Fraud review</text>
      </g>
    </svg>
  );
}
```

## Tree or org chart

Each level on one row, children centerd under their parent, right-angled lines from parent to child.
For more than three levels or nine boxes, split the tree over two slides.

```jsx
const BOX_W = 260;
const BOX_H = 74;

export default function Drivers({ tokens }) {
  return (
    <svg viewBox="0 0 1213 360">
      <g id="links" anchor="Links">
        <polyline points="606,94 606,150 180,150 180,210" fill="none" stroke={tokens.muted} strokeWidth={2} />
        <line x1={606} y1={94} x2={606} y2={210} stroke={tokens.muted} strokeWidth={2} />
        <polyline points="606,94 606,150 1033,150 1033,210" fill="none" stroke={tokens.muted} strokeWidth={2} />
      </g>
      <g id="time" anchor="Days to settle">
        <rect x={606 - BOX_W / 2} y={20} width={BOX_W} height={BOX_H} rx={6} fill={tokens.structure} />
        <text id="time-label" x={606} y={64} textAnchor="middle" fontSize={20} fontWeight="bold" fill={tokens.background}>Days to settle</text>
      </g>
      <g id="wait" anchor="Waiting for papers">
        <rect x={180 - BOX_W / 2} y={210} width={BOX_W} height={BOX_H} rx={6} fill={tokens.accent} />
        <text id="wait-label" x={180} y={253} textAnchor="middle" fontSize={18} fontWeight="bold" fill={tokens.background}>Waiting for papers</text>
      </g>
      <g id="assess" anchor="Assessment">
        <rect x={606 - BOX_W / 2} y={210} width={BOX_W} height={BOX_H} rx={6} fill="none" stroke={tokens.structure} strokeWidth={2} />
        <text id="assess-label" x={606} y={253} textAnchor="middle" fontSize={18}>Assessment</text>
      </g>
      <g id="pay" anchor="Payment">
        <rect x={1033 - BOX_W / 2} y={210} width={BOX_W} height={BOX_H} rx={6} fill="none" stroke={tokens.structure} strokeWidth={2} />
        <text id="pay-label" x={1033} y={253} textAnchor="middle" fontSize={18}>Payment</text>
      </g>
    </svg>
  );
}
```

## Roadmap with gates

Columns are equal periods, rows are workstreams, bars run from start to end, and a diamond is a
decision that can stop the work. Say at the gate what has to be true.

```jsx
const L = 210;
const Q = 250;
const ROW_1 = 90;
const ROW_2 = 190;
const BAR_H = 56;

export default function Roadmap({ tokens }) {
  return (
    <svg viewBox="0 0 1213 380">
      <g id="periods" anchor="Quarters">
        <text id="q1" x={L + Q * 0.5} y={30} textAnchor="middle" fontSize={17} fontWeight="bold">Q1</text>
        <text id="q2" x={L + Q * 1.5} y={30} textAnchor="middle" fontSize={17} fontWeight="bold">Q2</text>
        <text id="q3" x={L + Q * 2.5} y={30} textAnchor="middle" fontSize={17} fontWeight="bold">Q3</text>
        <text id="q4" x={L + Q * 3.5} y={30} textAnchor="middle" fontSize={17} fontWeight="bold">Q4</text>
        <line x1={L} y1={50} x2={L + Q * 4} y2={50} stroke={tokens.muted} strokeWidth={1} />
      </g>
      <g id="pilot" anchor="Pilot">
        <text id="pilot-name" x={0} y={ROW_1 + 34} fontSize={17} fontWeight="bold">Intake pilot</text>
        <rect x={L} y={ROW_1} width={Q * 1.4} height={BAR_H} rx={4} fill={tokens.accent} />
        <text id="pilot-label" x={L + 16} y={ROW_1 + 34} fontSize={17} fill={tokens.background}>One queue, 40 people</text>
      </g>
      <g id="rollout" anchor="Rollout">
        <text id="rollout-name" x={0} y={ROW_2 + 34} fontSize={17} fontWeight="bold">Rollout</text>
        <rect x={L + Q * 1.6} y={ROW_2} width={Q * 2.4} height={BAR_H} rx={4} fill="none" stroke={tokens.structure} strokeWidth={2} />
        <text id="rollout-label" x={L + Q * 1.6 + 16} y={ROW_2 + 34} fontSize={17}>Both queues</text>
      </g>
      <g id="gate" anchor="Go or no-go">
        <line x1={L + Q * 1.5} y1={50} x2={L + Q * 1.5} y2={290} stroke={tokens.structure} strokeWidth={1} strokeDasharray="6 4" />
        <polygon points="585,290 605,310 585,330 565,310" fill={tokens.structure} />
        <text id="gate-label" x={L + Q * 1.5 + 34} y={316} fontSize={17}>Go if errors stay under 2%</text>
      </g>
    </svg>
  );
}
```

## The rest, by geometry

- **Flow.** Equal boxes on one row with arrows between; for more than five steps, two rows read left to
  right, joined by a right-angled line. A loop back runs below the row, dashed, with a label.
- **Architecture.** Layers from top to bottom: people, applications, services, data. Each layer is a wide
  outlined rect with its name at the left and its parts as boxes inside. Arrows only for the flows the
  slide talks about.
- **Pillars.** Three to five columns of equal width and height, 24 units apart, each with a heading and a
  few short lines, on a base or under a roof only if that means something.
- **Value chain.** Chevrons in a row as polygons: `x,y x+w-30,y x+w,y+h/2 x+w-30,y+h x,y+h x+30,y+h/2`, each
  starting 10 units before the last one's point ends. Fill the one in question, outline the others.
- **Timeline to scale.** One horizontal line; place each event at `L + W * days / total`, so distance is
  time. Alternate labels above and below when they come close.
- **Funnel.** Centerd bars on rows of equal height, each as wide as its number, with the number inside and
  the drop to the next stage at the right. If the numbers are the point, use a bar chart, largest first.
- **Operating model.** A row for who decides, a row for who does the work and a row for what supports them,
  with the changed box in the accent color.
