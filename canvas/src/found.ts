// What the command menu finds by typing besides the commands with a key: every kind of chart, the
// transitions, a new deck, and the fields of the details panel by what people call them.
import { CHARTS, picture } from './ChartKinds';
import type { Command } from './commands';
import type { Element } from './deck';
import { KINDS } from './Presenting';
import { has, leaves } from './properties';

interface Field {
  /** Its label in the panel. */
  label: string;
  title: string;
  also: string[];
  /** Whether an element has it. */
  of: (e: Element) => boolean;
}

const ofChart =
  (...not: string[]) =>
  (e: Element) =>
    e.type === 'chart' && !not.includes(String(e.chart));
const PLAIN = ['pie', 'doughnut', 'waterfall', 'funnel', 'scatter', 'bubble'];
const any = (property: Parameters<typeof has>[1]) => (e: Element) =>
  leaves([e]).some((leaf) => has(leaf, property));

const FIELDS: Field[] = [
  {
    label: 'Sort',
    title: 'Sort the chart',
    also: ['order', 'largest', 'smallest', 'rank'],
    of: ofChart('line', 'area', 'waterfall', 'scatter', 'bubble'),
  },
  {
    label: 'Target',
    title: 'Target line on the chart',
    also: ['goal', 'limit', 'plan', 'reference'],
    of: ofChart(...PLAIN),
  },
  {
    label: 'Growth',
    title: 'Growth arrow on the chart',
    also: ['change', 'difference', 'cagr'],
    of: ofChart(...PLAIN, 'percentColumn', 'percentBar'),
  },
  {
    label: 'Pick out',
    title: 'Pick out one part of the chart',
    also: ['highlight', 'emphasize', 'accent'],
    of: ofChart('area'),
  },
  {
    label: 'Line scale',
    title: 'Scale of the line',
    also: ['second axis', 'secondary axis'],
    of: (e) => e.type === 'chart' && e.chart === 'combo',
  },
  {
    label: 'Show the values',
    title: 'Values on the chart',
    also: ['labels', 'numbers', 'data labels'],
    of: ofChart('scatter', 'bubble'),
  },
  {
    label: 'Name the points',
    title: 'Names on the points of the chart',
    also: ['labels'],
    of: (e) => e.type === 'chart' && ['scatter', 'bubble'].includes(String(e.chart)),
  },
  { label: 'Title', title: 'Title of the chart', also: ['exhibit', 'heading'], of: ofChart() },
  {
    label: 'Units',
    title: 'Units of the chart',
    also: ['currency', 'dollar', 'percent', '%', 'format'],
    of: ofChart(),
  },
  { label: 'Source', title: 'Source of the chart', also: ['footnote', 'citation'], of: ofChart() },
  { label: 'Fill', title: 'Fill color', also: ['background', 'shade', 'paint'], of: any('fill') },
  { label: 'Line', title: 'Line color', also: ['border', 'outline', 'stroke'], of: any('fill') },
  { label: 'Color', title: 'Text color', also: ['font color'], of: any('font') },
  { label: 'Font', title: 'Font', also: ['typeface', 'heading', 'body'], of: any('font') },
  { label: 'Size', title: 'Text size', also: ['font size', 'larger', 'smaller'], of: any('size') },
  { label: 'Shape', title: 'Change the shape', also: ['form'], of: (e) => e.type === 'shape' },
  { label: 'Fit', title: 'Fit of the picture', also: ['crop'], of: (e) => e.type === 'image' },
  {
    label: 'What it shows',
    title: 'Description of the picture',
    also: ['alt text', 'accessibility'],
    of: (e) => e.type === 'image',
  },
];

const CONTROLS = '.dk-properties :is(select, input, textarea, button)';

/** The control of a field in the details panel, by the label a person sees. */
export const controlOf = (label: string) =>
  [
    ...document.querySelectorAll<HTMLElement & { labels?: NodeListOf<HTMLLabelElement> }>(CONTROLS),
  ].find(
    (control) =>
      control.ariaLabel === label ||
      [...(control.labels ?? [])].some((l) => l.textContent?.trim() === label),
  );

export function foundCommands({
  picked,
  elements,
  transition,
  enabled,
  onField,
  onKind,
  onChart,
  onTransition,
  onDeck,
}: {
  picked: Element[];
  /** What is on the slide. */
  elements: Element[];
  /** How the slide comes in. */
  transition: string;
  enabled: boolean;
  /** Go to a field of the panel, for the element `on`. */
  onField: (label: string, on: Element) => void;
  /** Draw the picked chart as another kind. */
  onKind: (chart: Element, kind: string) => void;
  /** Add a chart. */
  onChart: (kind: string) => void;
  onTransition: (kind: string | null) => void;
  onDeck: () => void;
}): Command[] {
  const command = (
    id: string,
    title: string,
    keywords: string[],
    can: boolean,
    run: () => void,
  ): Command => ({ id, title, group: '', keys: '', keywords, enabled: enabled && can, run });
  const chart = picked.length === 1 && picked[0]!.type === 'chart' ? picked[0]! : undefined;
  return [
    ...CHARTS.map(({ kind, name, also = [], picture: of }) => ({
      ...command(
        `chart.${kind}`,
        chart ? `Change the chart to ${name.toLowerCase()}` : `Chart: ${name.toLowerCase()}`,
        ['chart', 'graph', 'plot', 'insert', ...also],
        true,
        () => (chart ? onKind(chart, kind) : onChart(kind)),
      ),
      icon: picture(of, 16),
    })),
    ...FIELDS.map(({ label, title, also, of }) => {
      // With nothing picked, the one thing on the slide that has it is meant.
      const all = (picked.length > 0 ? picked : elements).filter(of);
      const on = picked.length > 0 || all.length === 1 ? all[0] : undefined;
      return command(`field.${label}`, title, also, !!on, () => on && onField(label, on));
    }),
    ...KINDS.map(([kind, name]) => ({
      ...command(
        `transition.${kind}`,
        kind === 'none' ? 'No transition' : `Transition: ${name.toLowerCase()}`,
        ['transition', 'animation', 'effect'],
        true,
        () => onTransition(kind === 'none' ? null : kind),
      ),
      checked: transition === kind,
    })),
    command('deck.new', 'New deck', ['create', 'presentation', 'start', 'blank'], true, onDeck),
  ];
}
