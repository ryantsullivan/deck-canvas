// What changes the words of what is selected, as commands: by a key and from the command menu, as the
// toolbar and the side panel do it.
import type { Command } from './commands';
import type { Element } from './deck';
import { isBold, isList, setBold, setList } from './markup';
import type { Look, ThemeTokens } from './model';
import { changed, leaves, styled } from './properties';

/** The elements with words that can be made bold. What the layout sets in bold has none to give. */
export const wordy = (elements: Element[], looks: Record<string, Look>): Element[] =>
  leaves(elements).filter(
    (e) =>
      ['text', 'shape'].includes(e.type) &&
      typeof e.text === 'string' &&
      e.text.trim() !== '' &&
      !looks[e.id]?.bold,
  );

export const allBold = (words: Element[]) =>
  words.length > 0 && words.every((e) => isBold(e.text as string));

/** All of the words bold, or none of them when they all are. */
export function emboldened(elements: Element[], looks: Record<string, Look>): Element[] {
  const words = wordy(elements, looks);
  const ids = new Set(words.map((e) => e.id));
  const bold = !allBold(words);
  return elements.map((e) =>
    changed(e, (leaf) =>
      ids.has(leaf.id) ? { ...leaf, text: setBold(leaf.text as string, bold) } : leaf,
    ),
  );
}

/** The next size of the pack from the one an element is drawn at; undefined past either end. */
function sizeFrom(e: Element, look: Look | undefined, theme: ThemeTokens, by: 1 | -1) {
  const set = (e.style as { size?: string | number } | undefined)?.size;
  const now = theme.sizes.find(([token]) => token === set)?.[1] ?? look?.size;
  if (now === undefined) return undefined;
  const steps = [...theme.sizes].sort(([, a], [, b]) => by * (a - b));
  return steps.find(([, size]) => by * (size - now) > 0.01)?.[0];
}

const ALIGNS = [
  ['left', 'Align text left', 'Mod-Shift-L'],
  ['center', 'Center text', 'Mod-Shift-E'],
  ['right', 'Align text right', 'Mod-Shift-R'],
] as const;

export function textCommands({
  elements,
  looks,
  theme,
  enabled,
  onChange,
}: {
  elements: Element[];
  looks: Record<string, Look>;
  theme: ThemeTokens | undefined;
  enabled: boolean;
  onChange: (elements: Element[]) => void;
}): Command[] {
  const all = leaves(elements);
  const words = all.filter((e) => ['text', 'shape'].includes(e.type));
  // A title is one line, which is no list.
  const lists = words.filter(
    (e) => e.zone !== 'title' && typeof e.text === 'string' && e.text.trim() !== '',
  );
  const sized = all.filter((e) => ['text', 'shape', 'table'].includes(e.type));
  const listed = lists.length > 0 && lists.every((e) => isList(e.text as string));
  const each = (among: Element[], change: (leaf: Element) => Element) => () =>
    onChange(
      elements.map((e) => changed(e, (leaf) => (among.includes(leaf) ? change(leaf) : leaf))),
    );
  const command = (
    id: string,
    title: string,
    keys: string,
    keywords: string[],
    on: boolean,
    run: () => void,
    whileTyping = false,
  ): Command => ({
    id: `text.${id}`,
    title,
    group: 'Text',
    keys,
    keywords: ['format', ...keywords],
    enabled: enabled && on,
    whileTyping: whileTyping && ((field) => !!field.closest('.dk-editor')),
    run,
  });
  const resize = (by: 1 | -1, title: string, keys: string) => {
    const next = new Map(
      sized.flatMap((e) => {
        const to = theme && sizeFrom(e, looks[e.id], theme, by);
        return to ? [[e, to] as const] : [];
      }),
    );
    return command(
      by > 0 ? 'larger' : 'smaller',
      title,
      keys,
      ['text size', 'font size', by > 0 ? 'bigger' : 'shrink'],
      next.size > 0,
      each([...next.keys()], (e) => styled('size', next.get(e)!)(e)),
      true,
    );
  };
  const bold = wordy(elements, looks);
  return [
    command('bold', 'Bold', 'Mod-B', ['strong', 'weight'], bold.length > 0, () =>
      onChange(emboldened(elements, looks)),
    ),
    command(
      'list',
      'Bulleted list',
      'Mod-Shift-8',
      ['bullets', 'points'],
      lists.length > 0,
      each(lists, (e) => ({ ...e, text: setList(e.text as string, !listed) })),
    ),
    resize(1, 'Larger text', 'Mod-Shift-.'),
    resize(-1, 'Smaller text', 'Mod-Shift-,'),
    ...ALIGNS.map(([value, title, keys]) =>
      command(
        `align.${value}`,
        title,
        keys,
        ['align text'],
        words.length > 0,
        each(words, styled('align', value)),
        true,
      ),
    ),
  ];
}
