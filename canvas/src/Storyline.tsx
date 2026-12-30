import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { browserMenu, Button, Tooltip } from '@canvas/design';
import { Plus } from '@canvas/design/icons';
import type { Slide } from './deck';
import { SlideMenu, SlidePress, useSlideDrag, type SlideActions } from './Filmstrip';
import { plain } from './markup';
import { typingStep, useLastSave, usePause, useUnsaved } from './pause';
import { retyped } from './rich';
import { hasTitle, titleOf } from './slides';

/** Give the keys to the title of the open slide in the storyline. */
export const focusStoryline = () =>
  document.querySelector<HTMLElement>('.dk-storyline [data-current] textarea')?.focus();

/**
 * The deck as its argument: the governing thought, then every slide's action title, in order. Read
 * down it to see whether the titles alone make the case. Titles are retyped in place, Enter starts
 * the next slide, and slides are dragged by their number to a new place.
 */
export function Storyline({
  thought,
  slides,
  current,
  skipped,
  editable,
  unsaved,
  onOpen,
  onLeave,
  onThought,
  onTitle,
  actions,
}: {
  thought: string;
  slides: Slide[];
  current: string | undefined;
  skipped: string[];
  editable: boolean;
  /** Words typed that could not go into the deck yet, by slide, or null for the thought. */
  unsaved: Map<string | null, string>;
  onOpen: (id: string) => void;
  /** Back to the slide. */
  onLeave: () => void;
  /** What has one `step` undoes together. */
  onThought: (text: string, step: string) => void;
  onTitle: (slide: Slide, text: string, step: string) => void;
  actions: SlideActions;
}) {
  const deck = slides.map((s) => s.id);
  const drag = useSlideDrag(deck, actions.move);
  const root = useRef<HTMLDivElement>(null);
  // Set as the person adds a slide, to type its title next.
  const added = useRef(false);
  const own: SlideActions = {
    ...actions,
    add: (after) => {
      if (!editable) return;
      added.current = true;
      actions.add(after);
    },
  };
  // Start at the open slide, and follow it as the person adds or moves one, which can take focus off
  // the page. Wherever else they are, a slide that changes under them leaves their place alone.
  const order = deck.join();
  useEffect(() => {
    const field = root.current?.querySelector<HTMLElement>('[data-current] textarea');
    const at = document.activeElement;
    if (!at || at === document.body || added.current) field?.focus();
    else field?.scrollIntoView({ block: 'nearest' });
    added.current = false;
  }, [current, order]);

  return (
    <div className="dk-storyline" ref={root}>
      <label className="dk-thought">
        <span>Governing thought</span>
        <Line
          value={unsaved.get(null) ?? thought}
          empty="The one sentence this deck argues"
          editable={editable}
          onSave={onThought}
          onLeave={onLeave}
          onEnter={() => root.current?.querySelector<HTMLElement>('li textarea')?.focus()}
        />
      </label>
      <ol {...drag.list}>
        {slides.map((slide, i) => {
          const { id } = slide;
          const skip = skipped.includes(id);
          const about = {
            n: i + 1,
            id,
            ids: [id],
            deck,
            skipped: skip,
            editable,
            actions: own,
            current: id === current,
          };
          return (
            <SlidePress
              key={id}
              {...about}
              onOpen={() => onOpen(id)}
              onClosed={() =>
                root.current?.querySelector<HTMLElement>('[data-current] textarea')?.focus()
              }
            >
              <li
                data-current={id === current || undefined}
                data-skipped={skip || undefined}
                data-drop={drag.mark(id)}
                onDragOver={(e) => drag.over(e, id)}
              >
                <Tooltip content="Drag to move" side="left" open={editable ? undefined : false}>
                  <span className="dk-story-n" {...(editable ? drag.handle(id) : {})}>
                    {i + 1}
                  </span>
                </Tooltip>
                <Line
                  label={`Title of slide ${i + 1}${skip ? ', skipped' : ''}`}
                  value={unsaved.get(id) ?? titleOf(slide)}
                  empty="What this slide says, as a sentence"
                  editable={editable}
                  waits={!hasTitle(slide)}
                  onFocus={() => onOpen(id)}
                  onSave={(text, step) => onTitle(slide, text, step)}
                  onLeave={onLeave}
                  onEnter={() => own.add(id)}
                />
                <SlideMenu {...about} />
              </li>
            </SlidePress>
          );
        })}
      </ol>
      <Button
        size="sm"
        variant="ghost"
        disabled={!editable}
        onClick={() => own.add(deck.at(-1) ?? null)}
      >
        <Plus size={14} aria-hidden="true" /> New slide
      </Button>
    </div>
  );
}

/**
 * One line of the storyline, which grows as it wraps and saves when the person pauses or leaves it. It
 * shows plain words, so the titles read as sentences, and those with a look of their own keep it.
 */
function Line({
  value,
  empty,
  label,
  editable,
  waits = false,
  onFocus,
  onSave,
  onLeave,
  onEnter,
}: {
  value: string;
  empty: string;
  label?: string;
  editable: boolean;
  /** Saves only when the person leaves it, as there is more to it than the words. */
  waits?: boolean;
  onFocus?: () => void;
  onSave: (text: string, step: string) => void;
  onLeave: () => void;
  onEnter: () => void;
}) {
  // What is typed since the person came; null shows the deck's own words, whoever changes them.
  const [typed, setTyped] = useState<string | null>(null);
  const words = plain(value);
  /**
   * The words the person began on, those last saved, and the step of undo that takes them back. `sent`
   * is what had been typed then: words saved once don't go over what someone else wrote since.
   */
  const began = useRef({ value: '', kept: '', sent: '', step: '' });
  const text = typed?.replace(/\s+/g, ' ').trim();
  useUnsaved(text !== undefined && text !== words);
  const keep = () => {
    const { value: from, kept, sent } = began.current;
    if (text === undefined || text === sent) return;
    began.current.sent = text;
    if (text === words) return;
    // From the words as they were, so that a pause halfway through a change does not lose their look.
    const base = value === kept ? from : value;
    began.current.kept = retyped(base, plain(base), text);
    onSave(began.current.kept, began.current.step);
  };
  usePause(waits ? null : typed, keep);
  const save = () => {
    keep();
    setTyped(null);
  };
  useLastSave(save);
  const keys = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === 'Enter') {
      e.preventDefault();
      save();
      onEnter();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      const { value: was, kept, step } = began.current;
      if (typed === null || typed === plain(was)) return onLeave();
      // What someone else wrote meanwhile stays.
      if (value !== was && value === kept) onSave(was, step);
      setTyped(null);
    }
  };
  return (
    <textarea
      rows={1}
      aria-label={label}
      placeholder={empty}
      value={typed ?? words}
      readOnly={!editable}
      onChange={(e) => {
        if (typed === null) began.current = { value, kept: value, sent: words, step: typingStep() };
        setTyped(e.target.value);
      }}
      onPointerDown={browserMenu.onPointerDown}
      onFocus={onFocus}
      onBlur={save}
      onKeyDown={keys}
      // Words have the browser's menu, for spelling and paste.
      onContextMenu={browserMenu.onContextMenu}
    />
  );
}
