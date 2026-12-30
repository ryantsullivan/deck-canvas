// What stands in the empty boxes of a layout in the picture of it: made-up words, numbers and bars at
// a size that still reads there, so that layouts are told apart by what they are for.
import type { Made } from './insert';
import type { Element, Slide } from './deck';
import type { Zone } from './model';
import { isHint } from './slides';

const NUMBERS = ['42%', '18', '3.1m', '7x'];
const POINTS = '- A first point\n- The next one\n- And a last';

/** The layouts whose largest box is made for a chart, by a word in their name. */
const CHARTED = /exhibit|scorecard|chart/;
/** The boxes beside a chart that hold words. */
const WORDS = /^(rail|band|next|ask)$/;

const chart = (n: number) => ({
  type: 'chart',
  chart: n % 2 === 0 ? 'column' : 'line',
  labels: false,
  data: {
    rows: [['', 'A'], ...[3, 5, 4, 7, 9].map((v, i) => [String(i + 1), n % 2 === 0 ? v : 10 - v])],
  },
});

const rows = {
  type: 'table',
  header: true,
  rows: [
    ['Work', 'Spring', 'Summer', 'Autumn'],
    ['First', 'Plan', 'Build', 'Run'],
    ['Second', '', 'Plan', 'Build'],
    ['Third', '', '', 'Plan'],
  ],
};

const SHADE = { fill: '#d9d9d6' };

const COVERS: Record<string, string> = {
  divider: 'The next part',
  closing: 'The line to remember',
};

/** Whether a box of a layout is for a list of points, going by the picture of the layout. */
export function forPoints(layout: string, name: string, zones: Zone[]): boolean {
  const zone = zones.find((z) => z.name === name);
  if (!zone) return false;
  const made = sample(layout, zone, 0, zones.some(isScale));
  return made.type === 'text' && String(made.text).startsWith('- ');
}

const isScale = (zone: Zone) => zone.role === 'axis';

/** What goes in one zone; `n` counts the ones of its kind before it. */
function sample(layout: string, zone: Zone, n: number, scaled: boolean): Made {
  const { name, role } = zone;
  const words = (text: string, size: number) => ({ type: 'text', text, style: { size } });
  if (/picture|image|photo/.test(name)) return { type: 'shape', shape: 'rect', style: SHADE };
  switch (role) {
    case 'title':
      return words('What this slide says', 34);
    case 'cover-title':
      return words(COVERS[layout] ?? 'The name of the deck', 54);
    case 'statement':
      return words(name === 'quote' ? '“It took nine days.”' : 'One line that has to land', 46);
    case 'lede':
      return words(name === 'title' ? 'Who said it' : 'A line that adds to it', 28);
    case 'heading':
      return words(['One', 'Two', 'Three', 'Four'][n] ?? 'More', 28);
    case 'callout':
      return words('The one thing to remember', 28);
    case 'number':
    case 'figure':
      return words(NUMBERS[n % NUMBERS.length]!, role === 'figure' ? 96 : 48);
    case 'label':
      return words(layout === 'roadmap' ? 'The decisions on the way' : 'What it counts', 22);
    case 'axis':
      return words('More →', 22);
  }
  if (CHARTED.test(layout) && !WORDS.test(name)) return chart(n);
  if (/table|roadmap/.test(layout)) return { ...rows, style: { size: 24 } };
  // Between two scales it is a field that things are sorted into.
  if (scaled) return { type: 'shape', shape: 'rect', text: 'Some', style: { ...SHADE, size: 26 } };
  // A small box has no room for three points.
  return words(zone.rect.h < 2.2 ? 'A point' : zone.rect.w < 3 ? '- One\n- Two' : POINTS, 26);
}

/** A slide with samples in its empty boxes, for a picture of its layout. */
export function sampled(slide: Slide, layout: string, zones: Zone[]): Slide {
  const scaled = zones.some(isScale);
  const seen = new Map<string, number>();
  const elements = slide.elements.map((e): Element => {
    const zone = isHint(e) && zones.find((z) => z.name === e.zone);
    if (!zone) return e;
    const n = seen.get(zone.role) ?? 0;
    seen.set(zone.role, n + 1);
    return { id: e.id, zone: zone.name, ...sample(layout, zone, n, scaled) };
  });
  return { ...slide, id: `in-${layout}`, elements };
}
