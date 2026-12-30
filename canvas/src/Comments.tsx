// The comments rail: the threads on the slide shown, and the composer for a new comment or Ask
// Claude on what is selected (the slide, one or more elements, or words picked while retyping).
// While the page is out of step with the engine the composers are disabled, not removed, so words
// already typed are still there when it is back.
import { useEffect, useRef, useState } from 'react';
import { Check, MessageSquare, Sparkles } from '@canvas/design/icons';
import {
  ASK_CLAUDE,
  browserMenu,
  Button,
  CommentHeader,
  CommentItem,
  CommentList,
  CommentText,
  Composer,
  ContextMenu,
  IconButton,
  pickedIn,
  QuestionStatus,
  ResolvedSummary,
  SentToClaude,
  ThreadCard,
  ThreadKicker,
  ThreadQuote,
  whoTalked,
  AI_COMMANDS,
  asksAi,
  authorName,
  THE_AI,
} from '@canvas/design';
import type * as Y from 'yjs';
import type { Element, Slide } from './deck';
import { findElement, partOf } from './edit';
import { offer } from './commands';
import { plain } from './markup';
import {
  addReply,
  ago,
  seenByClaude,
  setStatus,
  startThread,
  waitsOnClaude,
  type Anchor,
  type Part,
  type Thread,
} from './threads';

/** Words picked inside an element's text while retyping it. */
export interface Quote {
  element: string;
  text: string;
}

/** What a right-click on a comment offers, on its card and on its mark on the slide. */
export function threadMenu(
  doc: Y.Doc,
  t: Thread,
  {
    editable,
    reply,
    closed = false,
    text = () => saidInThread(t),
  }: {
    editable: boolean;
    reply: () => void;
    /** Resolved and folded, so there is no field to reply in. */
    closed?: boolean;
    /** What Copy text takes. */
    text?: () => string;
  },
) {
  return [
    [
      offer('thread.reply', 'Reply', reply, editable && !closed),
      offer('thread.copy', 'Copy text', () => {
        // The browser can refuse, and then there is nothing to copy with.
        navigator.clipboard.writeText(text()).catch(() => {});
      }),
    ],
    [
      t.status === 'resolved'
        ? offer('thread.reopen', 'Reopen', () => setStatus(doc, t.id, 'open'), editable)
        : offer('thread.resolve', 'Resolve', () => setStatus(doc, t.id, 'resolved'), editable),
    ],
  ];
}

const saidInThread = (t: Thread) => t.comments.map((c) => c.body.trim()).join('\n\n');

interface Props {
  /** The slide is not the one shown. */
  hidden: boolean;
  doc: Y.Doc;
  slide: Slide;
  threads: Thread[];
  /** The last comment that Claude has read of each thread. */
  read: Map<string, string>;
  /** Claude hears of a comment by itself now. */
  listening: boolean;
  /** A text with the facts it cites filled in. */
  said: (text: string) => string;
  selected: string[];
  quote: Quote | null;
  /** The part of a diagram that is picked. */
  part: Part | null;
  editable: boolean;
  /** The thread to go to, as its mark on the slide was pressed; a new object each time. */
  asked: { thread: string } | null;
  onFocusThread: (elements: string[], part?: string) => void;
  /** A new thread took the picked words; they are not offered again. */
  onQuoteUsed: () => void;
  /** A new thread was sent, or given up. */
  onDone: () => void;
}

/** Bring a thread in sight, and what its reply is sent with, which shows once its field has the keys. */
const showCard = (thread: string) => {
  cardOf(thread)?.scrollIntoView(SHOWN);
  requestAnimationFrame(() => {
    const reply = field(thread);
    if (reply === document.activeElement) reply?.closest('.dc-composer')?.scrollIntoView(SHOWN);
  });
};

const SHOWN: ScrollIntoViewOptions = { block: 'nearest' };

const cardOf = (thread: string) => document.querySelector(`[data-thread="${thread}"]`);

/** Where a reply to a thread is typed. */
const field = (thread: string) =>
  document.querySelector<HTMLElement>(`[data-thread="${thread}"] textarea`);

function short(text: string, n: number): string {
  const one = text.replace(/\s+/g, ' ').trim();
  return one.length > n ? `${one.slice(0, n - 1)}…` : one;
}

/** What a thread is on, in words: its quote, the element's text, or the element's kind. */
function onWhat(slide: Slide, anchor: Anchor, said: (text: string) => string): string {
  if (anchor.quote) return anchor.quote;
  if (anchor.part) return anchor.part.name;
  const ids = anchor.elements?.length ? anchor.elements : anchor.element ? [anchor.element] : [];
  if (ids.length === 0) return 'The whole slide';
  if (ids.length > 1) return `${ids.length} elements`;
  const el = findElement(slide.elements, ids[0]!);
  if (!el) return 'An element that has gone';
  if (typeof el.text === 'string' && el.text.trim()) {
    const [first, ...rest] = plain(said(el.text))
      .split('\n')
      .filter((line) => line.trim());
    if (first) return rest.length > 0 ? `${first}…` : first;
  }
  return `The ${el.type}`;
}

/** The anchor for a new thread on what is selected now. */
function anchorFor(
  slide: Slide,
  selected: string[],
  quote: Quote | null,
  part: Part | null,
): Anchor {
  const anchor: Anchor = { slide: slide.id };
  if (selected.length === 1) anchor.element = selected[0];
  if (selected.length > 1) {
    anchor.element = selected[0];
    anchor.elements = [...selected];
  }
  if (quote && selected.length === 1 && quote.element === selected[0]) anchor.quote = quote.text;
  else if (part && selected.length === 1) anchor.part = part;
  return anchor;
}

/** Someone's name in the middle of a sentence. */
const inSentence = (name: string) => (name === 'You' ? 'you' : name);

export function Comments({
  hidden,
  doc,
  slide,
  threads,
  read,
  listening,
  said,
  selected,
  quote,
  part,
  editable,
  asked,
  onFocusThread,
  onQuoteUsed,
  onDone,
}: Props) {
  const [draft, setDraft] = useState<{ anchor: Anchor; toClaude: boolean } | null>(null);
  const [active, setActive] = useState<string | null>(null);
  const [open, setOpen] = useState<Set<string>>(new Set());
  const mine = threads.filter((t) => t.anchor.slide === slide.id);
  const openOnes = mine.filter((t) => (t.status ?? 'open') === 'open');
  const resolved = mine.filter((t) => t.status === 'resolved');

  const section = useRef<HTMLElement>(null);
  /** What Copy text takes, as the menu opened. */
  const copied = useRef('');
  // Begun by a key, it can be below what shows; its field takes focus without scrolling.
  useEffect(() => {
    if (draft) section.current?.querySelector('[data-draft]')?.scrollIntoView({ block: 'nearest' });
  }, [draft]);

  // What is selected has its properties above the comments, which moves the card that was pressed.
  const pressed = useRef({ thread: '', at: 0 });
  useEffect(() => {
    if (Date.now() - pressed.current.at < 1000) showCard(pressed.current.thread);
  }, [selected]);
  const sent = useRef('');
  useEffect(() => {
    if (!sent.current || !cardOf(sent.current)) return;
    showCard(sent.current);
    sent.current = '';
  }, [threads]);
  // A slide that is opened again is not asked for again.
  const went = useRef<typeof asked>(null);
  useEffect(() => {
    if (!asked || asked === went.current || hidden || !mine.some((t) => t.id === asked.thread))
      return;
    went.current = asked;
    setActive(asked.thread);
    field(asked.thread)?.focus({ preventScroll: true });
    showCard(asked.thread);
    // Only when it is asked, not as the threads change.
  }, [asked]);

  const begin = (toClaude: boolean) => {
    const anchor = anchorFor(slide, selected, quote, part);
    if (anchor.quote) onQuoteUsed();
    setDraft({ anchor, toClaude });
  };
  const post = (body: string) => {
    if (!draft) return;
    const thread = startThread(doc, draft.anchor, body, draft.toClaude);
    setActive(thread);
    // The card shows that it was sent, and can be below the edge of a long panel.
    sent.current = thread;
    pressed.current = { thread, at: Date.now() };
    setDraft(null);
    onDone();
  };
  const focus = (t: Thread) => {
    setActive(t.id);
    pressed.current = { thread: t.id, at: Date.now() };
    const ids = t.anchor.elements?.length
      ? t.anchor.elements
      : t.anchor.element
        ? [t.anchor.element]
        : [];
    const tops = ids.map((id) => partOf(slide, id)?.id).filter((id): id is string => !!id);
    onFocusThread([...new Set(tops)], t.anchor.part?.id);
  };

  const card = (t: Thread) => {
    const isResolved = t.status === 'resolved';
    const collapsed = isResolved && !open.has(t.id);
    const first = t.comments[0];
    const toClaude = t.comments.some((c) => c.toClaude || c.author.kind === 'claude');
    const words = () => {
      const here = document.querySelector(`[data-thread="${t.id}"]`);
      const picked = here && pickedIn(here);
      if (picked) return picked;
      return saidInThread(t);
    };
    return (
      <li key={t.id}>
        <ContextMenu
          label="This comment"
          onOpen={() => {
            copied.current = words();
          }}
          disabled={false}
          groups={threadMenu(doc, t, {
            editable,
            reply: () => field(t.id)?.focus(),
            closed: collapsed,
            text: () => copied.current,
          })}
        >
          <ThreadCard
            data-thread={t.id}
            status={isResolved ? 'resolved' : 'open'}
            active={active === t.id}
            collapsed={collapsed}
            claude={toClaude}
            aria-label={`Comment on ${short(onWhat(slide, t.anchor, said), 60)}`}
            onMouseDown={(e) => {
              if (!(e.target as HTMLElement).closest('button, textarea')) focus(t);
            }}
          >
            <ThreadQuote>{short(onWhat(slide, t.anchor, said), 140)}</ThreadQuote>
            {collapsed && first ? (
              <ResolvedSummary
                onExpand={() => setOpen((s) => new Set(s).add(t.id))}
                onReopen={() => editable && setStatus(doc, t.id, 'open')}
              >
                Resolved, with {whoTalked(t.comments.map((c) => inSentence(authorName(c.author))))}
              </ResolvedSummary>
            ) : (
              <>
                <CommentList>
                  {t.comments
                    .filter((c) => c.body.trim())
                    .map((c, i, all) => (
                      <CommentItem
                        key={c.id}
                        kind={c.author.kind === 'claude' ? 'claude' : 'person'}
                      >
                        <CommentHeader
                          name={authorName(c.author)}
                          kind={c.author.kind === 'claude' ? 'claude' : 'person'}
                          dateTime={c.createdAt}
                          time={ago(c.createdAt)}
                          actions={
                            i === 0 &&
                            editable &&
                            (isResolved ? (
                              <Button
                                size="sm"
                                variant="ghost"
                                onClick={() => setStatus(doc, t.id, 'open')}
                              >
                                Reopen
                              </Button>
                            ) : (
                              <IconButton
                                label="Resolve"
                                size="sm"
                                onClick={() => setStatus(doc, t.id, 'resolved')}
                              >
                                <Check size={15} aria-hidden="true" />
                              </IconButton>
                            ))
                          }
                        />
                        <CommentText>{c.body}</CommentText>
                        {/* What still waits for an answer has where it stands under the thread. */}
                        {c.toClaude &&
                          !(
                            waitsOnClaude(t) &&
                            all.slice(i).every((x) => x.author.kind !== 'claude')
                          ) && <SentToClaude />}
                      </CommentItem>
                    ))}
                </CommentList>
                {waitsOnClaude(t) && (
                  <QuestionStatus
                    state={seenByClaude(t, read) ? 'seen' : listening ? 'waiting' : 'away'}
                  />
                )}
                <fieldset className="dk-compose" disabled={!editable} {...browserMenu}>
                  <Composer
                    label="Reply"
                    placeholder="Reply"
                    submitLabel="Reply"
                    compact
                    mentionsClaude={asksAi}
                    onSubmit={(body) => {
                      sent.current = t.id;
                      addReply(doc, t.id, body);
                    }}
                    onCancel={onDone}
                    onLeave={onDone}
                  />
                </fieldset>
              </>
            )}
          </ThreadCard>
        </ContextMenu>
      </li>
    );
  };

  return (
    <section ref={section} className="dk-comments" hidden={hidden} aria-label="Comments">
      <div className="dk-comments-actions">
        <Button
          size="sm"
          disabled={!editable || !!draft}
          data-begin="comment"
          onClick={() => begin(false)}
        >
          <MessageSquare size={14} aria-hidden="true" />
          Comment
        </Button>
        <Button
          size="sm"
          disabled={!editable || !!draft}
          data-begin="ask"
          onClick={() => begin(true)}
        >
          <Sparkles size={14} aria-hidden="true" />
          {AI_COMMANDS.ask}
        </Button>
      </div>
      {draft && (
        <ThreadCard data-draft claude={draft.toClaude} active aria-label="New comment">
          {draft.toClaude && <ThreadKicker />}
          <ThreadQuote>{short(onWhat(slide, draft.anchor, said), 140)}</ThreadQuote>
          <fieldset className="dk-compose" disabled={!editable}>
            <Composer
              label={draft.toClaude ? `Question for ${THE_AI}` : 'Comment'}
              placeholder={draft.toClaude ? ASK_CLAUDE.placeholder : 'Add a comment'}
              submitLabel={draft.toClaude ? ASK_CLAUDE.submit : 'Comment'}
              toClaude={draft.toClaude}
              mentionsClaude={asksAi}
              autoFocus
              onSubmit={post}
              onCancel={() => {
                setDraft(null);
                onDone();
              }}
              onLeave={onDone}
            />
          </fieldset>
        </ThreadCard>
      )}
      {mine.length === 0 && !draft && (
        <p className="dk-comments-empty">No comments on this slide.</p>
      )}
      <ol className="dk-threads">
        {openOnes.map(card)}
        {resolved.map(card)}
      </ol>
    </section>
  );
}
