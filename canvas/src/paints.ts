// The colours and sizes of the brand pack, as choices a person can pick from.
import type { Swatch } from '@canvas/design';
import type { Element } from './deck';
import type { ThemeTokens } from './model';

const SIZE_NAMES: Record<string, string> = {
  'cover-title': 'Cover title',
  statement: 'Statement',
  title: 'Title',
  lede: 'Lede',
  body: 'Body',
  'body-sm': 'Small body',
  chart: 'Chart',
  small: 'Small',
};

function colorName(token: string): string {
  const words = token.replace('-', ' ');
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** How light a colour is, from 0 to 1, as WCAG measures it. */
function light(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((at) => {
    const c = parseInt(hex.slice(at, at + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
}

/** Whether words in the accent colour can be read in an element: not on a fill much like it. */
export function accentShows(theme: ThemeTokens, e: Element | undefined): boolean {
  if (e?.type !== 'shape') return true;
  const fill = String((e.style as { fill?: string } | undefined)?.fill ?? 'accent');
  const of = (name: string) => theme.colors.find(([token]) => token === name)?.[1];
  const [under, accent] = [of(fill), of('accent')];
  if (!under || !accent) return fill !== 'accent';
  const [a, b] = [light(under), light(accent)];
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05) >= 3;
}

/** Each size of the pack: its token, and its name with its points. */
export function sizes(theme: ThemeTokens): [string, string][] {
  return theme.sizes.map(([t, pt]) => [t, `${SIZE_NAMES[t] ?? t}, ${pt}`]);
}

/** What a property is when the person leaves it to the layout. */
export const AS_LAYOUT = 'Set by the layout';

/**
 * The pack's colours as swatches, after choices of another kind such as none. A colour the pack has
 * under two names shows once, unless the second is the one in use.
 */
export function paints(theme: ThemeTokens, used: string | undefined, first: Swatch[]): Swatch[] {
  const seen = new Set<string>();
  const kept = theme.colors.filter(([token, color]) => {
    const twin = theme.colors.some(([t, c]) => t === used && c === color);
    const show = twin ? token === used : !seen.has(color);
    seen.add(color);
    return show;
  });
  return [
    ...first,
    ...kept.map(([token, color]) => ({ value: token, name: colorName(token), color })),
  ];
}
