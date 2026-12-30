// The marks of open comments on the slide: a small button at the corner of what each is about, or at
// the corner of the slide, which leads to the comment beside it.
import { useState, type SyntheticEvent } from 'react';
import { MessageSquare } from '@canvas/design/icons';
import { ContextMenu, Tooltip, type MenuEntry } from '@canvas/design';
import type { Slide } from './deck';
import { around, PAGE_H, PAGE_W, partOf, type Box } from './edit';
import type { Thread } from './threads';

export interface Mark {
  thread: string;
  /** The elements it is on; none for the slide as a whole. */
  elements: string[];
  /** Its first words. */
  words: string;
  claude: boolean;
  /** When something was last said in it. */
  last: number;
}

export const markOf = (t: Thread): Mark => ({
  thread: t.id,
  elements: t.anchor.elements ?? (t.anchor.element ? [t.anchor.element] : []),
  words: t.comments[0]?.body.replace(/\s+/g, ' ').trim() ?? '',
  claude: t.comments.some((c) => c.toClaude || c.author.kind === 'claude'),
  last: Math.max(0, ...t.comments.map((c) => Date.parse(c.createdAt) || 0)),
});

export function Marks({
  marks,
  slide,
  boxOf,
  onMark,
  menuOf,
}: {
  marks: Mark[];
  slide: Slide;
  /** Where an element of the slide is drawn. */
  boxOf: (id: string) => Box | undefined;
  onMark?: (thread: string) => void;
  /** What can be done to a comment, for a right-click on its mark. */
  menuOf?: (thread: string) => MenuEntry[][];
}) {
  /** What was opened last, and when anything had last been said in the comments it shares a mark with. */
  const [opened, setOpened] = useState<{ thread: string; last: number } | null>(null);
  const [about, setAbout] = useState('');
  // Comments on the same thing share a mark.
  const places = new Map<string, { at: Box | null; marks: Mark[] }>();
  for (const mark of marks) {
    const ids = mark.elements.flatMap((id) => partOf(slide, id)?.id ?? []);
    const at = around(ids.flatMap((id) => boxOf(id) ?? []));
    const key = at ? `${at.x + at.w} ${at.y}` : '';
    const place = places.get(key) ?? { at, marks: [] };
    place.marks.push(mark);
    places.set(key, place);
  }
  const drawn = [...places].map(([key, { at, marks }]) => {
    // The one with the newest words first, and with each press the next one.
    marks.sort((a, b) => b.last - a.last);
    const { last } = marks[0]!;
    const before = opened?.last === last ? marks.findIndex((m) => m.thread === opened.thread) : -1;
    const next = marks[(before + 1) % marks.length]!;
    const words = next.words.length > 80 ? `${next.words.slice(0, 79)}…` : next.words;
    const many = marks.length > 1 ? `${marks.length} comments` : 'Comment';
    return (
      <Tooltip key={key} content={words} side="top">
        <button
          type="button"
          data-about={next.thread}
          className="dk-comment-mark"
          aria-label={`${many}: ${words}`}
          data-claude={marks.some((m) => m.claude) || undefined}
          data-whole={!at || undefined}
          // Too near the top of the slide to be above it.
          data-inside={(at && at.y < 0.3) || undefined}
          style={
            at
              ? {
                  left: `${(Math.min(PAGE_W, at.x + at.w) / PAGE_W) * 100}%`,
                  top: `${(Math.max(0, at.y) / PAGE_H) * 100}%`,
                }
              : undefined
          }
          onClick={() => {
            setOpened({ thread: next.thread, last });
            onMark?.(next.thread);
          }}
        >
          <MessageSquare size={12} aria-hidden="true" />
          {marks.length > 1 && marks.length}
        </button>
      </Tooltip>
    );
  });
  // Its menu is in the page of the slide only for React; what is pressed there is not for the slide.
  const stop = (e: SyntheticEvent) => e.stopPropagation();
  return (
    <div
      className="dk-marks"
      onPointerDown={stop}
      onDoubleClick={stop}
      onContextMenu={stop}
      onKeyDown={stop}
    >
      <ContextMenu
        label="This comment"
        groups={about ? (menuOf?.(about) ?? []) : []}
        onOpen={({ target }) =>
          setAbout(target.closest<HTMLElement>('[data-about]')?.dataset.about ?? '')
        }
      >
        <div className="dk-marks">{drawn}</div>
      </ContextMenu>
    </div>
  );
}
