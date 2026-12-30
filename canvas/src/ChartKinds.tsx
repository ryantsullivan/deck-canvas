// The kinds of chart, by what they look like.
import type { ReactNode } from 'react';
import { Button, CommandDropdown, MenuPictures, PropertyRow } from '@canvas/design';
import { ChevronDown } from '@canvas/design/icons';
import { offer } from './commands';

/** Each kind with its name, its picture on a field of 24 by 18, and what else people call it. */
export const CHARTS: { kind: string; name: string; also?: string[]; picture: ReactNode }[] = [
  {
    kind: 'column',
    name: 'Columns',
    also: ['bar', 'vertical', 'histogram'],
    picture: <path d="M3 10h4v7H3zM10 5h4v12h-4zM17 1h4v16h-4z" />,
  },
  {
    kind: 'stackedColumn',
    name: 'Stacked columns',
    also: ['bar'],
    picture: (
      <>
        <path d="M3 12h4v5H3zM10 10h4v7h-4zM17 8h4v9h-4z" />
        <path data-soft d="M3 8h4v4H3zM10 5h4v5h-4zM17 1h4v7h-4z" />
      </>
    ),
  },
  {
    kind: 'percentColumn',
    name: 'Columns to 100%',
    also: ['bar', 'share', 'percent', 'stacked'],
    picture: (
      <>
        <path d="M3 12h4v5H3zM10 9h4v8h-4zM17 6h4v11h-4z" />
        <path data-soft d="M3 1h4v11H3zM10 1h4v8h-4zM17 1h4v5h-4z" />
      </>
    ),
  },
  {
    kind: 'bar',
    name: 'Bars',
    also: ['horizontal'],
    picture: <path d="M3 1h18v4H3zM3 7h12v4H3zM3 13h7v4H3z" />,
  },
  {
    kind: 'stackedBar',
    name: 'Stacked bars',
    also: ['horizontal'],
    picture: (
      <>
        <path d="M3 1h10v4H3zM3 7h8v4H3zM3 13h5v4H3z" />
        <path data-soft d="M13 1h8v4h-8zM11 7h6v4h-6zM8 13h4v4H8z" />
      </>
    ),
  },
  {
    kind: 'percentBar',
    name: 'Bars to 100%',
    also: ['horizontal', 'share', 'percent', 'stacked'],
    picture: (
      <>
        <path d="M3 1h12v4H3zM3 7h9v4H3zM3 13h6v4H3z" />
        <path data-soft d="M15 1h6v4h-6zM12 7h9v4h-9zM9 13h12v4H9z" />
      </>
    ),
  },
  {
    kind: 'line',
    name: 'Line',
    also: ['trend', 'time'],
    picture: <path data-line d="M2 14l6-6 5 4 9-10" />,
  },
  {
    kind: 'area',
    name: 'Area',
    also: ['trend', 'time'],
    picture: (
      <>
        <path data-soft d="M2 13l6-5 5 3 9-8v14H2z" />
        <path data-line d="M2 13l6-5 5 3 9-8" />
      </>
    ),
  },
  {
    kind: 'combo',
    name: 'Columns and a line',
    also: ['combo', 'combination', 'second axis', 'secondary'],
    picture: (
      <>
        <path data-soft d="M3 12h4v5H3zM10 10h4v7h-4zM17 7h4v10h-4z" />
        <path data-line d="M3 8l9-4 9-2" />
      </>
    ),
  },
  {
    kind: 'pie',
    name: 'Pie',
    also: ['share', 'circle'],
    picture: (
      <>
        <path data-soft d="M11 2a7.5 7.5 0 1 0 7.5 7.5H11z" />
        <path d="M13 0a7.5 7.5 0 0 1 7.5 7.5H13z" />
      </>
    ),
  },
  {
    kind: 'doughnut',
    name: 'Doughnut',
    also: ['donut', 'ring', 'share', 'circle'],
    picture: (
      <>
        <path data-ring data-soft d="M12 3a6 6 0 1 0 6 6" />
        <path data-ring d="M12 3a6 6 0 0 1 6 6" />
      </>
    ),
  },
  {
    kind: 'waterfall',
    name: 'Waterfall',
    also: ['bridge', 'walk'],
    picture: (
      <>
        <path d="M2 8h4v9H2zM18 3h4v14h-4z" />
        <path data-soft d="M7.3 4h4v4h-4zM12.7 1h4v5h-4z" />
      </>
    ),
  },
  {
    kind: 'funnel',
    name: 'Funnel',
    also: ['pipeline', 'conversion'],
    picture: <path d="M2 1h20v4H2zM5 7h14v4H5zM9 13h6v4H9z" />,
  },
  {
    kind: 'scatter',
    name: 'Scatter',
    also: ['points', 'xy', 'dots'],
    picture: (
      <>
        <path data-line d="M3 1v16h19" />
        <path d="M8 11a1.7 1.7 0 1 0 .01 0zM12 6a1.7 1.7 0 1 0 .01 0zM18 2a1.7 1.7 0 1 0 .01 0zM16 10a1.7 1.7 0 1 0 .01 0z" />
      </>
    ),
  },
  {
    kind: 'bubble',
    name: 'Bubbles',
    also: ['points', 'dots', 'size'],
    picture: (
      <>
        <path data-line d="M3 1v16h19" />
        <path data-soft d="M10 7a3.5 3.5 0 1 0 .01 0z" />
        <path d="M17 2a2.5 2.5 0 1 0 .01 0zM18 11a1.4 1.4 0 1 0 .01 0z" />
      </>
    ),
  },
];

export const picture = (of: ReactNode, wide = 24) => (
  <svg className="dk-kind" viewBox="0 0 24 18" width={wide} height={wide * 0.75} aria-hidden="true">
    {of}
  </svg>
);

/** The kind of a chart, chosen from pictures of all of them. */
export function ChartKind({
  value,
  onChange,
}: {
  value: string;
  onChange: (kind: string) => void;
}) {
  const now = CHARTS.find((c) => c.kind === value);
  const kinds = CHARTS.map(({ kind, name, picture: of }) => ({
    ...offer(`kind.${kind}`, name, () => kind !== value && onChange(kind)),
    icon: picture(of, 32),
    checked: kind === value,
  }));
  return (
    <PropertyRow label="Chart">
      <CommandDropdown
        label="Kind of chart"
        groups={[]}
        after={(choose) => (
          <MenuPictures label="Kind of chart" commands={kinds} choose={choose} across={3} named />
        )}
        trigger={
          <Button size="sm" className="dk-kind-now" aria-label={`Chart, ${now?.name ?? value}`}>
            {now && picture(now.picture, 20)}
            <span className="dk-look-value">{now?.name ?? value}</span>
            <ChevronDown size={14} aria-hidden="true" />
          </Button>
        }
      />
    </PropertyRow>
  );
}
