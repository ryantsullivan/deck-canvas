// What can be set about the selected elements, and setting it: values the brand pack knows, by token.
import type { Element } from './deck';
import { isBox, isFlowing } from './edit';
import type { Look, ThemeTokens, Zone } from './model';

export type Property = 'font' | 'size' | 'color' | 'align' | 'anchor' | 'fill' | 'line';

const TEXT = ['text', 'shape'];
/** What is set there is for the words that go in it. */
const EMPTY = ['placeholder'];

/** The types of element each property means something for. */
const FOR: Record<Property, string[]> = {
  font: [...TEXT, ...EMPTY, 'table', 'chart'],
  size: [...TEXT, ...EMPTY, 'table', 'chart'],
  color: [...TEXT, ...EMPTY, 'table', 'icon'],
  align: [...TEXT, ...EMPTY, 'image'],
  anchor: [...TEXT, ...EMPTY, 'image'],
  fill: ['shape', 'box'],
  line: ['shape', 'connector'],
};

/** The elements a change is for: groups stand for what they hold, and a box also for itself. */
export function leaves(elements: Element[]): Element[] {
  return elements.flatMap((e) => {
    if (!Array.isArray(e.children)) return [e];
    const inside = leaves(e.children as Element[]);
    return isBox(e) ? [e, ...inside] : inside;
  });
}

/** An element changed by `change`, or each one inside it when it is a group; a box itself too. */
export function changed(e: Element, change: (leaf: Element) => Element): Element {
  if (!Array.isArray(e.children)) return change(e);
  const next = { ...e, children: (e.children as Element[]).map((c) => changed(c, change)) };
  return isBox(e) ? change(next) : next;
}

/** The elements a property is set on: a box has a fill of its own, apart from what it holds. */
export function aims(elements: Element[], property: Property): Element[] {
  if (property !== 'fill') return leaves(elements).filter((e) => has(e, property));
  return elements.flatMap((e) => (isBox(e) ? [e] : leaves([e]).filter((x) => has(x, property))));
}

/** An element with a property set for it and what it holds, or left to the layout for `undefined`. */
export function withStyle(e: Element, property: string, value: string | undefined): Element {
  const change = styled(property, value);
  return property === 'fill' && isBox(e) ? change(e) : changed(e, change);
}

/** Whether a property means something for an element. Words in rows and columns can have a fill too. */
export function has(e: Element, property: Property): boolean {
  if (property === 'fill' && e.type === 'text') return isFlowing(e);
  return FOR[property].includes(e.type);
}

type Style = Record<string, unknown>;

/** What an element has where it sets nothing itself, except for what the panel says the layout sets. */
function unset(
  e: Element,
  property: Property,
  zones: Zone[],
  looks: Record<string, Look>,
): string | undefined {
  const text = ['text', 'placeholder'].includes(e.type);
  const zone = zones.find((z) => z.name === e.zone);
  const defaults: Partial<Record<Property, string>> = {
    // As it is drawn, since words written from the right begin there.
    align: text ? (looks[e.id]?.align ?? zone?.align ?? 'left') : 'center',
    anchor: text ? (zone?.anchor ?? 'top') : 'middle',
    fill: e.type === 'shape' && !isFlowing(e) ? 'accent' : undefined,
    line: e.type === 'connector' ? 'structure' : 'none',
  };
  return defaults[property];
}

/**
 * The value elements share on a slide with these `zones`, `undefined` when it is left to the layout,
 * or `'mixed'`.
 */
export function shared(
  elements: Element[],
  property: Property,
  zones: Zone[],
  looks: Record<string, Look>,
): string | undefined {
  const values = new Set(
    aims(elements, property).map(
      (e) => (e.style as Style | undefined)?.[property] ?? unset(e, property, zones, looks),
    ),
  );
  if (values.size > 1) return 'mixed';
  const [value] = values;
  return value === undefined ? undefined : String(value);
}

/** The color an element's words, or an icon, are drawn in. */
export const drawnColor = (
  e: Element,
  looks: Record<string, Look>,
  theme: ThemeTokens,
): string | undefined =>
  looks[e.id]?.color ??
  (e.type === 'icon' ? theme.colors.find(([token]) => token === 'accent')?.[1] : undefined);

/** An element with a property set, or left to the layout for `undefined`. */
export function styled(property: string, value: string | undefined) {
  return (e: Element): Element => {
    if (property in FOR && !has(e, property as Property)) return e;
    const { [property]: _old, ...rest } = (e.style ?? {}) as Style;
    const style = value === undefined ? rest : { ...rest, [property]: value };
    const { style: _before, ...plain } = e;
    return (Object.keys(style).length > 0 ? { ...plain, style } : plain) as Element;
  };
}

/** What a selection is called: its type, or how many there are. `typing` is while its words are. */
export function called(elements: Element[], typing = false): string {
  if (elements.length !== 1) return `${elements.length} elements`;
  const names: Record<string, string> = {
    connector: 'Line',
    image: 'Picture',
    placeholder: typing ? 'Text' : 'Empty box',
  };
  const { type, name } = elements[0]!;
  if (typeof name === 'string' && name) return name;
  return names[type] ?? type.charAt(0).toUpperCase() + type.slice(1);
}

/** An element with some of its fields set, or left out for `undefined`. */
export function withFields(e: Element, fields: Record<string, unknown>): Element {
  const next: Element = { ...e, ...fields };
  for (const [name, value] of Object.entries(fields)) if (value === undefined) delete next[name];
  return next;
}
