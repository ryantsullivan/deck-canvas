// The toolbar that floats over what is selected on the slide: the few things people change most, the
// rest behind a menu, and Claude last. The rail has every property.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { flushSync } from 'react-dom';
import { DropdownMenu, Popover, Toolbar } from 'radix-ui';
import {
  CommandItems,
  focusChosen,
  Swatches,
  Tooltip,
  type MenuEntry,
  useToolbarPlace,
  AI_COMMANDS,
} from '@canvas/design';
import {
  Baseline,
  Bold,
  ChevronDown,
  Highlighter,
  List,
  MessageSquare,
  MoreHorizontal,
  PaintBucket,
  Sparkles,
  Table,
  TextAlignCenter,
  TextAlignEnd,
  TextAlignStart,
} from '@canvas/design/icons';
import type { Command } from './commands';
import type { Element } from './deck';
import { iconOf } from './icons';
import type { Look, ThemeTokens, Zone } from './model';
import { AS_LAYOUT, paints, sizes } from './paints';
import {
  aims,
  changed,
  drawnColor,
  has,
  leaves,
  shared,
  styled,
  withStyle,
  type Property,
} from './properties';
import { pickedLook, toggleAccent, toggleList, type PickedLook } from './field';
import { allBold, emboldened, wordy } from './textCommands';
import { embolden, TYPED } from './TypeInPlace';

const ALIGNS = [
  { value: 'left', name: 'Left', Icon: TextAlignStart },
  { value: 'center', name: 'Center', Icon: TextAlignCenter },
  { value: 'right', name: 'Right', Icon: TextAlignEnd },
];

/** The field the person types in on the slide. */
const field = () => document.querySelector<HTMLElement>('.dk-typing');

/** How the words picked in that field look, as the person goes through them. */
function usePicked(typing: boolean): PickedLook | null {
  const [look, setLook] = useState<PickedLook | null>(null);
  useEffect(() => {
    if (!typing) return setLook(null);
    const read = () => {
      const el = field();
      if (!el) return;
      const next = pickedLook(el);
      setLook((was) => (JSON.stringify(was) === JSON.stringify(next) ? was : next));
    };
    read();
    document.addEventListener('selectionchange', read);
    document.addEventListener(TYPED, read);
    return () => {
      document.removeEventListener('selectionchange', read);
      document.removeEventListener(TYPED, read);
    };
  }, [typing]);
  return look;
}

const tooLong = (lines: number) =>
  `The words run ${lines === 1 ? 'a line' : `${lines} lines`} past the end of their box.`;

/** The boxes that parts of the stage take on the screen. */
const boxes = (parts: string) =>
  [...document.querySelectorAll(`#dk-stage ${parts}`)].map((el) => el.getBoundingClientRect());

/** What is selected and the marks of the comments on it, which stand at its corner. */
const withMarks = (selected: DOMRect[]) => [
  ...selected,
  ...boxes('.dk-comment-mark').filter((mark) =>
    selected.some((b) => Math.abs(mark.right - b.right) < 2 && Math.abs(mark.bottom - b.top) < 2),
  ),
];

/** Where the words of the other elements are, which the bar stays clear of if it can. */
const elsewhere = (ids: string[]) =>
  [...document.querySelectorAll('#dk-stage .dk-editor g[data-id] text')]
    .filter((text) => !ids.some((id) => text.closest(`[data-id="${CSS.escape(id)}"]`)))
    .map((text) => text.getBoundingClientRect());

export function SelectionBar({
  elements,
  looks,
  zones,
  theme,
  typing,
  editable,
  data,
  fill,
  arrange,
  group,
  left,
  more,
  over,
  onChange,
  onComment,
  onAsk,
  onDone,
}: {
  /** What is selected, at the top level of the slide. */
  elements: Element[];
  /** How the text of each element is set where it is drawn. */
  looks: Record<string, Look>;
  zones: Zone[];
  theme: ThemeTokens;
  /** The person is typing in the text of the element. */
  typing: boolean;
  editable: boolean;
  /** Opens the cells of the selected chart or table. */
  data?: Command;
  /** What an empty box of the layout can hold besides words. */
  fill: Command[];
  /** Lines up several elements. */
  arrange: Command[][];
  group: Command;
  /** For what was moved out of its row or column: back to it, and what becomes of its room. */
  left: Command[];
  /** Everything else. */
  more: MenuEntry[][];
  /** The words run past the end of their box: by how many lines, and the size at which they fit. */
  over?: { lines: number; size: string | undefined };
  onChange: (elements: Element[]) => void;
  onComment: () => void;
  onAsk: () => void;
  /** Back to the slide. */
  onDone: () => void;
}) {
  const bar = useRef<HTMLDivElement>(null);
  const inField = usePicked(typing);
  useToolbarPlace(bar, {
    view: () => document.getElementById('dk-stage'),
    over: () => withMarks(boxes(':is(.dk-selection, .dk-retype)')),
    avoid: () => [...elsewhere(elements.map((e) => e.id)), ...boxes('.dk-comment-mark')],
    content: () => document.querySelector('#dk-stage .dk-editor'),
  });
  const chosen = useRef<Command | null>(null);
  /** Whether a menu closed as the person pressed elsewhere, which has the keys from then on. */
  const outside = useRef(false);
  const pressed = (e: Event) => {
    // The bar takes no keys from a press, so one on it leaves them to the slide.
    outside.current = !bar.current?.contains(e.target as Node);
  };
  const closed = (e: Event) => {
    e.preventDefault();
    const command = chosen.current;
    if (command || !outside.current) onDone();
    chosen.current = null;
    outside.current = false;
    if (command) setTimeout(command.run);
  };
  const [paint, setPaint] = useState<Property | null>(null);

  // An empty box has no words to look any way yet; what it will hold comes first.
  const all = leaves(elements).filter((e) => e.type !== 'placeholder');
  const any = (property: Property) =>
    aims(elements, property).some((e) => e.type !== 'placeholder');
  const look = (property: Property) => shared(elements, property, zones, looks);
  const each = (change: (e: Element) => Element) =>
    onChange(elements.map((e) => changed(e, change)));
  const set = (property: Property, value: string) =>
    onChange(elements.map((e) => withStyle(e, property, value === 'layout' ? undefined : value)));
  // Text only: a picture also lines up in its box and a chart has sizes too, which the rail sets.
  const worded = (e: Element) => !['image', 'chart', 'box'].includes(e.type);
  const texts = all.filter(worded);
  const textLook = (property: Property) => shared(texts, property, zones, looks);
  const setText = (property: Property, value: string) => {
    const change = styled(property, value === 'layout' ? undefined : value);
    each((e) => (worded(e) ? change(e) : e));
  };

  // Words the layout sets in bold already have no bold to give or take.
  const words = wordy(elements, looks);

  const color = (token: string | undefined) => theme.colors.find(([t]) => t === token)?.[1];
  /** What is the same for all of them. */
  const shown = <T,>(values: (T | undefined)[]) =>
    values.every((value) => value === values[0]) ? values[0] : undefined;
  const points =
    theme.sizes.find(([t]) => t === textLook('size'))?.[1] ??
    (textLook('size') === 'mixed' ? undefined : shown(texts.map((e) => looks[e.id]?.size)));
  const align = ALIGNS.find((a) => a.value === textLook('align')) ?? ALIGNS[0]!;

  /** A press on the bar leaves the keys, and the words being typed, where they are. */
  const hold = (e: React.PointerEvent | React.MouseEvent) => e.preventDefault();
  /** Leave the words being typed, which saves them and what is picked in them, and then go on. */
  const leaving = (act: () => void) => () => {
    flushSync(() => field()?.blur());
    act();
  };

  const button = (
    label: string,
    child: ReactNode,
    onClick: () => void,
    { pressed, keys, claude }: { pressed?: boolean; keys?: string; claude?: boolean } = {},
  ) => (
    <Tooltip content={label} shortcut={keys} side="top">
      <Toolbar.Button
        className={`dc-bubble-button${claude ? ' dc-bubble-button-wide dc-bubble-claude' : ''}`}
        aria-label={label}
        aria-pressed={pressed}
        disabled={!editable}
        onClick={onClick}
      >
        {child}
      </Toolbar.Button>
    </Tooltip>
  );
  const opens = (label: string, child: ReactNode, content: ReactNode, wide = false) => (
    <DropdownMenu.Root modal={false}>
      <Tooltip content={label} side="top">
        <Toolbar.Button asChild disabled={!editable}>
          <DropdownMenu.Trigger
            className={`dc-bubble-button${wide ? ' dc-bubble-button-wide' : ''}`}
            aria-label={label}
          >
            {child}
          </DropdownMenu.Trigger>
        </Toolbar.Button>
      </Tooltip>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          className="dc-menu"
          align="start"
          sideOffset={8}
          collisionPadding={8}
          onInteractOutside={pressed}
          onCloseAutoFocus={closed}
        >
          {content}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
  const picks = (value: string, options: [string, ReactNode][], onPick: (v: string) => void) => (
    <DropdownMenu.RadioGroup value={value} onValueChange={onPick}>
      {options.map(([v, name]) => (
        <DropdownMenu.RadioItem key={v} value={v} className="dc-menu-item">
          <span className="dc-menu-check">
            <DropdownMenu.ItemIndicator>✓</DropdownMenu.ItemIndicator>
          </span>
          <span className="dc-menu-label">{name}</span>
        </DropdownMenu.RadioItem>
      ))}
    </DropdownMenu.RadioGroup>
  );
  const colors = (property: Property, label: string, icon: ReactNode, first: string) => {
    const value = look(property) ?? (first === 'layout' ? 'layout' : undefined);
    const now =
      color(value) ??
      (property === 'color'
        ? shown(all.map((e) => drawnColor(e, looks, theme)))
        : shown(aims(elements, property).map((e) => looks[e.id]?.fill))) ??
      'transparent';
    return (
      <Popover.Root
        open={paint === property}
        onOpenChange={(open) => setPaint(open ? property : null)}
      >
        <Tooltip content={label} side="top">
          <Toolbar.Button asChild disabled={!editable}>
            <Popover.Trigger className="dc-bubble-button dk-paint" aria-label={label}>
              {icon}
              <span className="dk-paint-now" style={{ background: now }} />
            </Popover.Trigger>
          </Toolbar.Button>
        </Tooltip>
        <Popover.Portal>
          <Popover.Content
            className="dc-menu dc-swatch-menu"
            aria-label={label}
            sideOffset={8}
            collisionPadding={8}
            onOpenAutoFocus={focusChosen}
            onInteractOutside={pressed}
            onCloseAutoFocus={closed}
          >
            <Swatches
              label={label}
              value={value}
              options={paints(theme, value, [
                {
                  value: first,
                  name: first === 'none' ? 'None' : AS_LAYOUT,
                },
              ])}
              onChange={(v) => set(property, v)}
              onPressed={() => setPaint(null)}
            />
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
    );
  };

  const shapes = any('fill');
  return (
    <Toolbar.Root
      ref={bar}
      className="dc-bubble-bar dk-bar"
      aria-label="What is selected"
      onPointerDown={hold}
      onMouseDown={hold}
      onKeyDown={(e) => {
        if (e.key !== 'Escape' || e.defaultPrevented) return;
        e.preventDefault();
        onDone();
      }}
    >
      {!typing && data?.enabled && (
        <Toolbar.Button
          className="dc-bubble-button dc-bubble-button-wide"
          disabled={!editable}
          onClick={data.run}
        >
          <Table size={15} aria-hidden="true" />
          {data.title}
        </Toolbar.Button>
      )}
      {!typing &&
        [...left, ...fill].map((c) => (
          <Toolbar.Button
            key={c.id}
            className="dc-bubble-button dc-bubble-button-wide"
            disabled={!editable || !c.enabled}
            onClick={c.run}
          >
            {c.icon}
            {c.title}
          </Toolbar.Button>
        ))}
      {!typing &&
        texts.some((e) => has(e, 'size')) &&
        opens(
          `Text size${points === undefined ? '' : `, ${Math.round(points)}`}`,
          <>
            <span className="dk-bar-size">
              {points === undefined ? 'Size' : Math.round(points)}
            </span>
            <ChevronDown size={12} aria-hidden="true" />
          </>,
          picks(textLook('size') ?? 'layout', [['layout', AS_LAYOUT], ...sizes(theme)], (v) =>
            setText('size', v),
          ),
          true,
        )}
      {!typing &&
        over &&
        (over.size ? (
          <Tooltip content={`${tooLong(over.lines)} This makes the type smaller.`} side="top">
            <Toolbar.Button
              className="dc-bubble-button dc-bubble-button-wide"
              disabled={!editable}
              onClick={() => {
                setText('size', over.size!);
                // The button goes with what it was for.
                onDone();
              }}
            >
              Make it fit
            </Toolbar.Button>
          </Tooltip>
        ) : (
          <span className="dk-bar-note">Too long for its box</span>
        ))}
      {typing && inField && (
        <>
          {!inField.boldAlready &&
            button('Bold', <Bold size={16} aria-hidden="true" />, embolden, {
              pressed: inField.bold,
              keys: 'Mod-B',
            })}
          {inField.accents &&
            button(
              'Accent color',
              <Highlighter size={16} aria-hidden="true" />,
              () => toggleAccent(field()!),
              { pressed: inField.accent, keys: 'Mod-Shift-H' },
            )}
          {!inField.oneLine &&
            button(
              'Bulleted list',
              <List size={16} aria-hidden="true" />,
              () => toggleList(field()!),
              { pressed: inField.list, keys: 'Mod-Shift-8' },
            )}
        </>
      )}
      {!typing &&
        words.length > 0 &&
        button(
          'Bold',
          <Bold size={16} aria-hidden="true" />,
          () => onChange(emboldened(elements, looks)),
          { pressed: allBold(words), keys: 'Mod-B' },
        )}
      {!typing && (
        <>
          {any('color') &&
            colors(
              'color',
              all.every((e) => e.type === 'icon') ? 'Icon color' : 'Text color',
              <Baseline size={16} aria-hidden="true" />,
              'layout',
            )}
          {shapes &&
            colors('fill', 'Fill color', <PaintBucket size={15} aria-hidden="true" />, 'none')}
          {texts.some((e) => has(e, 'align')) &&
            opens(
              'Align text',
              <align.Icon size={16} aria-hidden="true" />,
              picks(
                textLook('align') ?? '',
                ALIGNS.map(({ value, name }) => [value, name]),
                (v) => setText('align', v),
              ),
            )}
          {elements.length > 1 && (
            <>
              {opens(
                'Line up',
                iconOf('align.left'),
                <CommandItems
                  menu={DropdownMenu}
                  groups={arrange}
                  onChoose={(c) => (chosen.current = c)}
                />,
              )}
              {button(group.title, iconOf('group'), group.run, { keys: group.keys })}
            </>
          )}
          {opens(
            'More actions',
            <MoreHorizontal size={16} aria-hidden="true" />,
            <CommandItems
              menu={DropdownMenu}
              groups={more}
              onChoose={(c) => (chosen.current = c)}
            />,
          )}
        </>
      )}
      <Toolbar.Separator className="dc-bubble-sep" />
      {button(
        'Comment on this',
        <MessageSquare size={16} aria-hidden="true" />,
        leaving(onComment),
        {
          keys: 'Alt-M',
        },
      )}
      {button(
        `${AI_COMMANDS.ask} about this`,
        <>
          <Sparkles size={15} aria-hidden="true" />
          Ask
        </>,
        leaving(onAsk),
        { keys: 'Alt-A', claude: true },
      )}
    </Toolbar.Root>
  );
}
