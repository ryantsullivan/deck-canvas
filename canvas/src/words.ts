// Two people changing the same words at the same time: neither loses what they wrote.

interface Edit {
  /** Where in the text they started from the change begins and ends. */
  start: number;
  end: number;
  put: string;
}

/** Words and the spaces between them, so a change never takes or leaves part of a word. */
const wordsOf = (text: string) => text.match(/\s+|\S+/g) ?? [];

/** The one stretch of `from` that became something else in `to`, in whole words. */
function editOf(from: string, to: string): Edit {
  const [a, b] = [wordsOf(from), wordsOf(to)];
  const most = Math.min(a.length, b.length);
  let start = 0;
  while (start < most && a[start] === b[start]) start += 1;
  let tail = 0;
  while (tail < most - start && a.at(-1 - tail) === b.at(-1 - tail)) tail += 1;
  const at = (words: string[]) => words.join('').length;
  return {
    start: at(a.slice(0, start)),
    end: at(a.slice(0, a.length - tail)),
    put: b.slice(start, b.length - tail).join(''),
  };
}

/** Where a place in `from` is in `to`. */
export function placeIn(from: string, to: string, at: number): number {
  const { start, end, put } = editOf(from, to);
  if (at <= start) return at;
  return at >= end ? at + put.length - (end - start) : start + put.length;
}

/**
 * `stored`, which is theirs, with what `mine` changed since `from`. Where both changed the same words, theirs stay and
 * the lines of mine that changed come after them.
 */
export function together(from: string, mine: string, stored: string): string {
  // Space at the end is not kept with the notes, so it is not a change of theirs.
  const theirs = stored.trimEnd() + from.slice(from.trimEnd().length);
  if (mine === theirs || mine === from) return theirs;
  if (theirs === from) return mine;
  const [a, b] = [editOf(from, mine), editOf(from, theirs)];
  if (a.end < b.start || b.end < a.start) {
    const [first, second] = a.start < b.start ? [a, b] : [b, a];
    return [
      from.slice(0, first.start),
      first.put,
      from.slice(first.end, second.start),
      second.put,
      from.slice(second.end),
    ].join('');
  }
  if (!a.put.trim()) return theirs;
  // The whole lines of mine that changed, so what is added reads by itself.
  const first = a.start + /^\s*/.exec(a.put)![0].length;
  const start = mine.lastIndexOf('\n', first - 1) + 1;
  const end = mine.indexOf('\n', a.start + a.put.trimEnd().length);
  const lines = mine.slice(start, end < 0 ? undefined : end).trim();
  return `${theirs.trimEnd()}\n\n${lines}`;
}

/** Words kept on each side of a change, so its place in a longer text is clear. */
const AROUND = 3;

/** What a change takes out and puts in, each with a few of the words around it. */
export function excerpts(from: string, to: string): [string, string] {
  const { start, end, put } = editOf(from, to);
  const before = wordsOf(from.slice(0, start));
  const after = wordsOf(from.slice(end));
  // Words and the spaces between them take turns.
  const lead =
    before.length > 2 * AROUND + 2
      ? `… ${before
          .slice(-2 * AROUND)
          .join('')
          .trimStart()}`
      : before.join('');
  const rest =
    after.length > 2 * AROUND + 2
      ? `${after
          .slice(0, 2 * AROUND)
          .join('')
          .trimEnd()} …`
      : after.join('');
  return [lead + from.slice(start, end) + rest, lead + put + rest];
}
