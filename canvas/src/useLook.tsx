// What a slide and its deck are drawn with: the layout and the brand pack, in the rail and by key.
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import type * as Y from 'yjs';
import { Button } from '@canvas/design';
import { ChevronDown } from '@canvas/design/icons';
import type { Command } from './commands';
import type { Deck, Slide } from './deck';
import { findElement, person, within, writeSlide } from './edit';
import { LayoutPicker } from './LayoutPicker';
import type { Model } from './model';
import { PackPicker } from './PackPicker';
import { newId, pasteSlide, setPack } from './slides';
import type { Sources } from './sources';
import { soon } from './turns';

/** A new slide before a layout is picked for it. */
const EMPTY: Slide = { id: 'new', layout: 'title-only', elements: [] };

/** Numbers as people list them: `2, 5 and 7`. */
const listed = (all: string[]) =>
  all.length < 2 ? all.join('') : `${all.slice(0, -1).join(', ')} and ${all.at(-1)}`;

export function useLook({
  doc,
  model,
  sources,
  deck,
  slides,
  slide,
  label,
  editable,
  onAdded,
  onSaid,
  onNote,
}: {
  doc: Y.Doc;
  model: Model | null;
  sources: Sources;
  deck: Deck | null;
  /** The deck's slides, in order. */
  slides: Slide[];
  slide: Slide | undefined;
  /** The name people see of the pack the deck is drawn with. */
  label: string | null;
  editable: boolean;
  /** A slide was added. */
  onAdded: (id: string) => void;
  /** Said to screen readers. */
  onSaid: (text: string) => void;
  onNote: (text: string) => void;
}): { commands: Command[]; section: ReactNode; dialog: ReactNode } {
  const [open, setOpen] = useState<'layout' | 'new' | 'pack' | null>(null);
  /** The slide whose layout is being changed; another may be shown if it leaves the deck. */
  const [target, setTarget] = useState<string | null>(null);
  const close = () => setOpen(null);
  const changeLayout = () => {
    if (!model || !slide) return;
    try {
      model.relayout(slide, slide.layout);
    } catch {
      onNote('This slide cannot be read, so its layout cannot be changed.');
      return;
    }
    setTarget(slide.id);
    setOpen('layout');
  };
  const gone = open === 'layout' && slide?.id !== target;
  useEffect(() => {
    if (!gone) return;
    setOpen(null);
    onNote('The slide was removed while its layout was being changed.');
  }, [gone, onNote]);
  // Slides on a layout the pack lacks do not show all they hold.
  const [lost, setLost] = useState<string[]>([]);
  useEffect(
    () =>
      soon(() => {
        const ids = model?.homeless(slides) ?? [];
        setLost((was) => {
          const now = ids.map((id) => String(slides.findIndex((s) => s.id === id) + 1));
          return was.join() === now.join() ? was : now;
        });
      }),
    [model, slides],
  );
  /** The page may have gone out of step with the engine while the dialog was open. */
  const write = (act: () => void) =>
    editable ? act() : onNote('Nothing changed: the deck is still connecting.');
  const named = (name: string) => model?.layouts().find((l) => l.name === name)?.label ?? name;

  /** The slide with a box in each place of its layout that has nothing, unless it has them all. */
  const full = useMemo(() => {
    if (!model || !slide) return null;
    try {
      const { elements } = slide;
      const ids = within(elements);
      const held = new Set(ids.map((id) => findElement(elements, id)!.zone));
      const empty = model.relayout({ ...slide, elements: [] }, slide.layout).elements;
      const missing = empty.filter((e) => !held.has(e.zone));
      for (const e of missing) if (ids.includes(e.id)) e.id = newId('e', (id) => ids.includes(id));
      return missing.length > 0 ? { ...slide, elements: [...elements, ...missing] } : null;
    } catch {
      return null;
    }
  }, [model, slide]);

  const commands: Command[] = [
    {
      id: 'slide.new.layout',
      title: 'New slide with a layout',
      group: 'Slides',
      keys: 'Alt-Shift-L',
      keywords: ['add', 'insert', 'template'],
      enabled: editable && !!model,
      run: () => setOpen('new'),
    },
    {
      id: 'slide.layout',
      title: 'Change layout',
      group: 'Slides',
      keys: 'Alt-Shift-E',
      keywords: ['template', 'zones', 'arrange'],
      enabled: editable && !!model && !!slide,
      run: changeLayout,
    },
    {
      id: 'slide.boxes',
      title: 'Bring back empty boxes',
      group: 'Slides',
      keys: 'Alt-Shift-O',
      keywords: ['placeholder', 'title', 'text', 'restore', 'zones'],
      enabled: editable && !!full,
      run: () => {
        person(doc, () => writeSlide(doc, full!), undefined, true);
        onSaid('The empty boxes of the layout are back.');
      },
    },
    {
      id: 'pack',
      title: 'Change brand pack',
      group: 'View',
      keys: 'Alt-Shift-F',
      keywords: ['theme', 'kit', 'fonts', 'colours', 'colors', 'template'],
      enabled: editable && !!model,
      run: () => setOpen('pack'),
    },
  ];

  const row = (name: string, value: string, kind: 'layout' | 'pack') => (
    <div className="dc-property">
      <span className="dc-property-label">{name}</span>
      <Button
        size="sm"
        disabled={!editable}
        onClick={() => (kind === 'layout' ? changeLayout() : setOpen(kind))}
      >
        <span className="dc-sr-only">{`Change ${name.toLowerCase()}: `}</span>
        <span className="dk-look-value">{value}</span>
        <ChevronDown size={14} aria-hidden="true" />
      </Button>
    </div>
  );
  const section = model && slide && (
    <section className="dk-properties dk-look" aria-label="Look">
      <h2>Look</h2>
      {row('Layout', named(slide.layout), 'layout')}
      {row('Brand', label ?? deck?.pack?.name ?? 'Neutral', 'pack')}
      <p className="dk-look-lost" role="status">
        {lost.length > 0 &&
          `This brand pack has no place for some of the content of ${lost.length === 1 ? 'slide' : 'slides'} ${listed(lost)}, so it is not shown. Change the layout to bring it back.`}
      </p>
    </section>
  );

  let dialog: ReactNode = null;
  if (model && open === 'new') {
    dialog = (
      <LayoutPicker
        model={model}
        sources={sources}
        slide={EMPTY}
        title="New slide with a layout"
        keepFocus
        onClose={close}
        onPick={(made) =>
          write(() => {
            onAdded(pasteSlide(doc, slide?.id ?? deck?.slides.at(-1) ?? null, made));
            onSaid(`New slide added: ${named(made.layout)}.`);
          })
        }
      />
    );
  } else if (model && slide && open === 'layout' && !gone) {
    dialog = (
      <LayoutPicker
        model={model}
        sources={sources}
        slide={slide}
        title="Change layout"
        onClose={close}
        onPick={(made) =>
          write(() => {
            if (made.layout === slide.layout) return;
            person(doc, () => writeSlide(doc, made), undefined, true);
            onSaid(`Layout changed to ${named(made.layout)}.`);
          })
        }
      />
    );
  } else if (open === 'pack') {
    dialog = (
      <PackPicker
        used={deck?.pack}
        onClose={close}
        onFailed={() => {
          close();
          onNote('The brand packs could not be listed: the canvas has stopped.');
        }}
        onPick={(pack) =>
          write(() => {
            if (setPack(doc, { name: pack.name, version: pack.version }))
              onSaid(`Brand pack changed to ${pack.label}.`);
          })
        }
      />
    );
  }
  return { commands, section, dialog };
}
