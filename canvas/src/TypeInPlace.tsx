// Typing in an element where it is on the slide, looking as it will when the person is done: the
// pack's own font, size and colours, real bold and bullets, and nothing around the words.
import { useEffect, useLayoutEffect, useRef, type CSSProperties } from 'react';
import { pressesKeys, REVIEW_KEYS } from '@canvas/design';
import { PAGE_W, type Box } from './edit';
import type { Look } from './model';
import {
  before,
  caretNear,
  copyWords,
  inLines,
  levelOf,
  lineAt,
  linesPicked,
  pasteWords,
  setLevel,
  toggleAccent,
  toggleList,
  Undo,
} from './field';
import { PAUSE_MS, useHolding } from './pause';
import { fromRight, markupOf, paragraphsOf, type LookOf } from './rich';

/** The measures the deck model sets text by (crates/deck-model/src/fit.rs), in lines and ems. */
const LINE = 1.2;
const BASELINE = LINE * 0.8;

/** A length on the page, for a box whose container is as wide as the page. */
const onPage = (inches: number) => `${(inches / PAGE_W) * 100}cqw`;

/** Put the words of the lines at the height the slide has them, whatever the font and the zoom. */
function settle(field: HTMLElement, base = BASELINE): void {
  const line = field.firstElementChild;
  if (!line) return;
  const size = parseFloat(getComputedStyle(field).fontSize);
  field.style.setProperty('--dk-lift', '0px');
  const probe = document.createElement('span');
  probe.style.display = 'inline-block';
  line.prepend(probe);
  const baseline = probe.getBoundingClientRect().bottom - line.getBoundingClientRect().top;
  probe.remove();
  field.style.setProperty('--dk-lift', `${(base - baseline / size).toFixed(4)}em`);
}

/** Said on the document after each change of the words. */
export const TYPED = 'dk-typed';

/** The font as CSS names it, then the one every renderer falls back to. */
const family = (font: string) => `${JSON.stringify(font)}, Inter, sans-serif`;

/** How the words of an element are set, for a box on the slide. */
export const lettering = (look: Look): CSSProperties => ({
  fontFamily: family(look.font),
  // A point is a 72nd of an inch.
  fontSize: onPage(look.size / 72),
  fontWeight: look.weight ?? (look.bold ? 700 : 400),
  textAlign: look.align,
  color: look.color,
  ...(look.line === undefined
    ? {}
    : {
        lineHeight: look.line,
        fontStyle: look.italic ? 'italic' : undefined,
        letterSpacing: look.spacing ? `${look.spacing / look.size}em` : undefined,
        textTransform: look.raised ? 'uppercase' : undefined,
      }),
});

/** How the words of a tag look beside the others, and the room a mark takes. */
const lookOfTag =
  (look: Look): LookOf =>
  ({ nth }) => {
    const own = nth === undefined ? undefined : look.tags?.[nth];
    if (!own) return {};
    if (own.w !== undefined) return { display: 'inline-block', width: onPage(own.w) };
    return {
      fontSize: `${(own.size ?? look.size) / look.size}em`,
      lineHeight: '1',
      color: own.color,
      fontWeight: String(own.weight ?? ''),
      fontStyle: own.italic ? 'italic' : '',
    };
  };

/** A marker in a text that a backslash keeps as characters. */
const KEPT = /\\(\*\*|\[\[|\]\])/;

/** Make the picked words semibold, or plain when they are. */
export function embolden(): void {
  const field = document.querySelector('.dk-typing');
  // Words the slide sets in bold already have none to give or take.
  if (!field || Number(getComputedStyle(field).fontWeight) >= 600) return;
  document.execCommand('styleWithCSS', false, 'false');
  document.execCommand('bold');
  // With only a caret the browser says nothing: it is about what is typed next.
  document.dispatchEvent(new Event(TYPED));
}

/** Words as a string in CSS. */
const cssString = (words: string) =>
  `"${words.replace(/["\\]/g, '\\$&').replaceAll('\n', '\\a ')}"`;

const SETTLE_KEYS = [REVIEW_KEYS.accept, REVIEW_KEYS.reject];

/** Whether an element is where words are typed on the slide. */
export const typedOnSlide = (at: Element | null) => !!at?.matches('.dk-typing');

export function TypeInPlace({
  box,
  frame,
  look,
  accent,
  accents,
  text,
  hint,
  all,
  oneLine,
  say,
  turns,
  onInput,
  onKeep,
  inCell,
  onCells,
  onTab,
  onDone,
}: {
  /** The element's own box, which gets the outline, in inches. */
  box: CSSProperties;
  /** Where the words go inside it, from its top left corner, in inches. */
  frame: Box;
  look: Look;
  /** The pack's accent colour. */
  accent: string;
  /** Words in that colour can be seen where they are. */
  accents: boolean;
  text: string;
  /** Shown until something is typed. */
  hint: string | undefined;
  /** Start with all of the words picked, instead of the caret after them. */
  all: boolean;
  /** Enter is the end of it, as in a title. */
  oneLine: boolean;
  /** What a citation says. */
  say: (cited: string) => string;
  /** Words of a language written from the right begin there, as the deck model has it. */
  turns: boolean;
  /** The words changed, and are this long now. */
  onInput: (length: number) => void;
  /** The words so far, when the person pauses. */
  onKeep: (text: string) => void;
  /** The words are those of a cell of a table, which grows with them. */
  inCell: boolean;
  /** Takes what is pasted when it is cells for a table, once the words so far are handed on. */
  onCells?: (text: string, html: string) => (() => void) | null;
  /** Tab outside of a list; `save` takes the words. */
  onTab: (back: boolean, save: () => void) => void;
  /** The words, at the end: null where nothing changed since they were last handed on. `quote` is what was picked in them. */
  onDone: (text: string | null, how: { quote: string; keys: boolean; enter: boolean }) => void;
}) {
  const field = useRef<HTMLDivElement>(null);
  const undo = useRef<Undo | null>(null);
  const done = useRef(false);
  /** What was handed on last, and the pause that hands on more. */
  const kept = useRef('');
  const pause = useRef(0);
  const hold = useHolding();
  const keep = () => {
    const now = markupOf(field.current!);
    hold(false);
    if (done.current || now === kept.current) return;
    kept.current = now;
    onKeep(now);
  };
  const latest = useRef(keep);
  latest.current = keep;
  useEffect(() => () => clearTimeout(pause.current), []);
  useLayoutEffect(() => {
    const el = field.current!;
    el.toggleAttribute('data-kept', KEPT.test(text));
    el.replaceChildren(...paragraphsOf(text, say, lookOfTag(look)));
    settle(el, look.base);
    kept.current = markupOf(el);
    done.current = false;
    el.focus({ preventScroll: true });
    const range = document.createRange();
    range.selectNodeContents(el);
    if (!all) range.collapse(false);
    getSelection()?.removeAllRanges();
    getSelection()?.addRange(range);
    inLines(el);
    showHint();
    undo.current = new Undo(el);
    // The browser's own menu can ask for undo too.
    const asked = (e: InputEvent) => {
      if (e.inputType !== 'historyUndo' && e.inputType !== 'historyRedo') return;
      e.preventDefault();
      turn(e.inputType === 'historyUndo' ? 'undo' : 'redo');
    };
    el.addEventListener('beforeinput', asked);
    return () => el.removeEventListener('beforeinput', asked);
    // Only when it opens: the words are the person's from then on.
  }, []);

  /** Nothing is written yet, though a box for points has its first bullet. */
  const empty = () => {
    const el = field.current!;
    const level = el.querySelector<HTMLElement>('[data-level]')?.dataset.level ?? '0';
    return !el.textContent && el.children.length < 2 && Number(level) < 2;
  };
  /** The hint shows while there is nothing else to see. */
  const showHint = () => {
    const el = field.current!;
    el.toggleAttribute('data-empty', empty());
    const plain = turns && look.align === 'left' && !el.querySelector('[data-level]');
    el.toggleAttribute('data-from-right', plain && fromRight(el.textContent ?? ''));
  };
  const told = () => onInput(field.current!.textContent!.length);
  /** The words changed for good: they are handed on once there are no more for a while. */
  const later = () => {
    hold(markupOf(field.current!) !== kept.current);
    clearTimeout(pause.current);
    // Words that no longer fit in their cell would lie over the rows below: the table makes room now.
    const el = field.current!;
    const over = inCell && el.offsetHeight > el.parentElement!.clientHeight + 1;
    pause.current = window.setTimeout(() => latest.current(), over ? 0 : PAUSE_MS);
  };
  const turn = (way: 'undo' | 'redo') => {
    if (undo.current![way]()) {
      showHint();
      told();
      later();
    }
  };
  /** The words changed: `kind` is what is taken back together when it goes on. */
  const changed = (kind?: string) => {
    inLines(field.current!);
    showHint();
    undo.current!.did(kind);
    // For the toolbar: a change of ours comes with no event of the browser.
    document.dispatchEvent(new Event(TYPED));
    told();
    later();
  };

  const finish = (keys: boolean, enter = false) => {
    if (done.current) return;
    done.current = true;
    hold(false);
    const now = markupOf(field.current!);
    const quote = getSelection()?.toString().trim() ?? '';
    // Words handed on before don't go over what someone else wrote since.
    onDone(now !== kept.current ? now : null, { quote, keys, enter });
  };

  const place = { top: 'flex-start', middle: 'center', bottom: 'flex-end' }[look.anchor];
  return (
    <div
      className="dk-retype"
      style={{ ...box, justifyContent: place }}
      onPointerDown={(e) => {
        e.stopPropagation();
      }}
      onDoubleClick={(e) => e.stopPropagation()}
      onMouseDown={(e) => {
        // Beside the words is still in the field.
        if (field.current!.contains(e.target as Node)) return;
        e.preventDefault();
        if (e.button === 0) caretNear(field.current!, e.clientX, e.clientY);
      }}
    >
      <div
        className="dk-words"
        style={{
          left: onPage(frame.x),
          top: onPage(frame.y),
          width: onPage(frame.w),
          height: onPage(frame.h),
          justifyContent: place,
        }}
      >
        <div
          ref={field}
          className="dk-typing"
          contentEditable
          suppressContentEditableWarning
          role="textbox"
          aria-multiline={!oneLine}
          aria-label="Text"
          aria-placeholder={hint}
          data-accents={accents || undefined}
          data-flow={look.gap !== undefined || undefined}
          data-hint={hint !== undefined || undefined}
          spellCheck
          style={
            {
              '--dk-in': onPage(1),
              '--dk-accent': accent,
              '--dk-gap': look.gap === undefined ? undefined : `${look.gap}em`,
              '--dk-step': look.step ? onPage(look.step) : undefined,
              '--dk-hint': hint === undefined ? undefined : cssString(hint),
              ...lettering(look),
            } as CSSProperties
          }
          onInput={(e) => {
            const { isComposing, inputType } = e.nativeEvent as InputEvent;
            // The words an input method has not settled on yet are its own.
            if (isComposing) {
              showHint();
              hold(true);
              return told();
            }
            const el = field.current!;
            changed(/^(insertText|delete)/.exec(inputType ?? '')?.[0]);
            // `- ` typed at the start of a line is a bullet, as it is in the markup. One that is
            // a bullet already takes the sign for that.
            const line = lineAt(el);
            if (inputType !== 'insertText' || !line) return;
            if (!/^[-*•][ \u00a0]$/.test(before(line))) return;
            const s = getSelection()!;
            const typed = document.createRange();
            typed.selectNodeContents(line);
            typed.setEnd(s.focusNode!, s.focusOffset);
            typed.deleteContents();
            if (!line.textContent) line.replaceChildren(document.createElement('br'));
            setLevel(line, Math.max(1, levelOf(line)));
            s.collapse(line, 0);
            changed();
          }}
          onCompositionEnd={() => changed()}
          onBlur={() => finish(false)}
          onCopy={(e) => {
            e.stopPropagation();
            if (copyWords(e.clipboardData)) e.preventDefault();
          }}
          onCut={(e) => {
            e.stopPropagation();
            if (!copyWords(e.clipboardData)) return;
            e.preventDefault();
            document.execCommand('delete');
          }}
          onPaste={(e) => {
            // Words from elsewhere take the look of the slide.
            e.preventDefault();
            e.stopPropagation();
            const { clipboardData: data } = e;
            const cells = onCells?.(data.getData('text/plain'), data.getData('text/html'));
            if (cells) {
              finish(true);
              return cells();
            }
            pasteWords(field.current!, e.clipboardData, say);
            changed();
          }}
          onKeyDown={(e) => {
            // The keys of an input method, such as Enter to take a word, are its own.
            if (e.nativeEvent.isComposing) return;
            if (SETTLE_KEYS.some((keys) => pressesKeys(e.nativeEvent, keys))) {
              // The page's own: they settle a suggestion, which needs the words so far on the slide.
              clearTimeout(pause.current);
              return keep();
            }
            const mod = e.metaKey || e.ctrlKey;
            const key = e.key.toLowerCase();
            const take = () => {
              e.preventDefault();
              e.stopPropagation();
            };
            if (e.key === 'Escape' || (e.key === 'Enter' && (mod || oneLine) && !e.shiftKey)) {
              take();
              finish(true, e.key === 'Enter' && !mod);
            } else if (mod && key === 'b') {
              take();
              embolden();
            } else if (mod && e.shiftKey && key === 'h') {
              take();
              toggleAccent(field.current!);
            } else if (mod && e.shiftKey && e.code === 'Digit8' && !oneLine) {
              take();
              toggleList(field.current!);
            } else if (mod && (key === 'z' || key === 'y')) {
              take();
              turn(key === 'y' || e.shiftKey ? 'redo' : 'undo');
            } else if (mod && (key === 'i' || key === 'u')) {
              take();
            } else if (e.key === 'Tab') {
              take();
              const lines = linesPicked(field.current!).filter((l) => levelOf(l) > 0);
              // The first point has none to go under, and one that is not in has no way out: from
              // there it goes on to the next box.
              const first = field.current!.firstElementChild;
              const stays = lines.every((l) => levelOf(l) === 1 && (e.shiftKey || l === first));
              if (stays) return onTab(e.shiftKey, () => finish(false));
              for (const l of lines) setLevel(l, Math.max(1, levelOf(l) + (e.shiftKey ? -1 : 1)));
              changed();
            } else if (e.key === 'Enter' || e.key === 'Backspace') {
              const line = lineAt(field.current!);
              const start = !!line && getSelection()!.isCollapsed && before(line) === '';
              // Enter in an empty bullet, and Backspace before its words, step out of it.
              if (levelOf(line) > 0 && start && (e.key === 'Backspace' || !line!.textContent)) {
                take();
                setLevel(line!, levelOf(line) - 1);
                changed();
              } else if (e.key === 'Enter') {
                take();
                document.execCommand('insertParagraph');
              }
            }
          }}
        />
      </div>
    </div>
  );
}
