// Claude's suggestions in the rail: each change with its reason, to accept or reject on its own, and
// the ones about the whole deck (a new order). Accept and Reject for all of a slide's changes sit
// above them; the bar at the foot of the page settles the whole deck.
import { useEffect, useRef } from 'react';
import { Button, ContextMenu, SuggestionCard, THE_AI, authorName } from '@canvas/design';
import { offer } from './commands';
import { inWords, type Review, type Suggestion } from './review';

export type Settle = (ids: string[], accept: boolean, key?: string) => void;

/** Names one change of a suggestion among all that are open. */
export const changeId = (suggestion: string, key: string) => `${suggestion} ${key}`;

export function Suggestions({
  title,
  suggestions,
  reviews,
  meant,
  order,
  editable,
  onSettle,
  onDone,
}: {
  title: string;
  suggestions: Suggestion[];
  reviews: Map<string, Review>;
  /** The change the arrows of the bar went to, by its `changeId`. */
  meant?: string;
  /** The deck's slide ids, to number slides. */
  order: string[];
  editable: boolean;
  onSettle: Settle;
  /** The last one was settled. */
  onDone: () => void;
}) {
  const section = useRef<HTMLElement>(null);
  useEffect(() => {
    if (meant) section.current?.querySelector('[data-meant]')?.scrollIntoView({ block: 'nearest' });
  }, [meant]);
  /** Settle some, and go on with the keys at the one that is next, or `onDone` after the last. */
  const settling = (ids: string[], accept: boolean, key?: string, at = 0) => {
    const card = (n: number) => section.current?.querySelectorAll<HTMLElement>('[data-change]')[n];
    const settled = key === undefined ? undefined : card(at);
    onSettle(ids, accept, key);
    requestAnimationFrame(() => {
      const left = section.current?.querySelectorAll('[data-change]').length ?? 0;
      // One that could not go in is still there, with the keys on it.
      if (settled?.isConnected) return;
      const buttons = card(Math.min(at, left - 1))?.querySelectorAll('button') ?? [];
      // A card that can only be rejected hides its Accept.
      const next = [...buttons].find((b) => b.checkVisibility());
      if (next) next.focus();
      else onDone();
    });
  };
  const cards = suggestions.flatMap((s) =>
    (reviews.get(s.id)?.changes ?? []).map((change) => ({ s, change })),
  );
  if (cards.length === 0) return null;
  const ids = suggestions.map((s) => s.id);
  const canAccept = cards.some(({ change }) => !change.stale);
  return (
    <section ref={section} className="dk-suggestions" aria-label={title}>
      <header className="dk-suggestions-head">
        <h2>{title}</h2>
        {cards.length > 1 && (
          <span className="dk-suggestions-all">
            <Button
              size="sm"
              disabled={!editable || !canAccept}
              onClick={() => settling(ids, true)}
            >
              Accept these
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={!editable}
              onClick={() => settling(ids, false)}
            >
              Reject these
            </Button>
          </span>
        )}
      </header>
      <fieldset className="dk-compose dk-suggestion-list" disabled={!editable}>
        {cards.map(({ s, change }, at) => {
          const words = inWords(s, change, order);
          const settle = (accept: boolean) => settling([s.id], accept, change.key, at);
          return (
            <ContextMenu
              key={changeId(s.id, change.key)}
              label="This suggestion"
              groups={[
                [
                  offer('suggestion.accept', 'Accept', () => settle(true), !change.stale),
                  offer('suggestion.reject', 'Reject', () => settle(false)),
                ],
              ]}
              disabled={!editable}
            >
              <SuggestionCard
                className={change.stale ? 'dk-stale' : undefined}
                data-change={change.key}
                data-meant={changeId(s.id, change.key) === meant || undefined}
                author={authorName(s.author)}
                claude={s.author.kind === 'claude'}
                reason={
                  change.stale
                    ? `${change.reason.replace(/[.\s]*$/, '.')} This part changed since, so it can no longer go in. Reject it, or ask ${THE_AI} again.`
                    : change.reason
                }
                deleted={words.deleted}
                inserted={words.inserted}
                summary={words.summary}
                onAccept={() => settle(true)}
                onReject={() => settle(false)}
              />
            </ContextMenu>
          );
        })}
      </fieldset>
    </section>
  );
}
