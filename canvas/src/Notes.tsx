import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { typingStep, useLastSave, usePause, useUnsaved } from './pause';
import { placeIn } from './words';

/** The speaker notes of the open slide, under it. Give each slide's a key of its own. */
export function Notes({
  notes,
  readOnly,
  onChange,
  onDone,
}: {
  notes: string;
  readOnly: boolean;
  /**
   * The notes as typed, and as they were when the person began on them or last saved. Returns them as
   * they are now, with anything written elsewhere meanwhile. What has one `step` undoes together.
   */
  onChange: (text: string, from: string, step: string) => string;
  onDone: () => void;
}) {
  // What is typed stays as it is in the field until the person leaves it, spaces at its end too.
  const [draft, setDraft] = useState<{ text: string; from: string; saved: boolean } | null>(null);
  const step = useRef('');
  const save = () => {
    if (!draft || draft.saved) return;
    const now = onChange(draft.text, draft.from, step.current);
    const mine = now.trimEnd() === draft.text.trimEnd();
    setDraft(mine ? { text: draft.text, from: draft.text, saved: true } : null);
  };
  usePause(draft, save);
  useUnsaved(!!draft && !draft.saved && draft.text.trimEnd() !== notes.trimEnd());
  useLastSave(save);
  // Notes that arrive from elsewhere after a save take the place of what was typed.
  const seen = useRef(notes);
  useEffect(() => {
    if (seen.current === notes) return;
    seen.current = notes;
    setDraft((d) => (d?.saved && d.text.trimEnd() !== notes.trimEnd() ? null : d));
  }, [notes]);
  const shown = draft?.text ?? notes;
  // Words that arrive while the person is in the field leave the cursor where it was in the text.
  const field = useRef<HTMLTextAreaElement>(null);
  const was = useRef({ text: shown, start: 0, end: 0 });
  const remember = (f: HTMLTextAreaElement) =>
    (was.current = { text: f.value, start: f.selectionStart, end: f.selectionEnd });
  useLayoutEffect(() => {
    const f = field.current!;
    const { text, start, end } = was.current;
    if (text !== shown && document.activeElement === f)
      f.setSelectionRange(placeIn(text, shown, start), placeIn(text, shown, end));
    remember(f);
  }, [shown]);
  return (
    <section className="dk-notes" aria-label="Speaker notes">
      <textarea
        ref={field}
        className="dk-notes-field"
        aria-label="Speaker notes"
        placeholder="Speaker notes. They are never on the slide."
        rows={3}
        readOnly={readOnly}
        value={shown}
        onSelect={(e) => remember(e.currentTarget)}
        onChange={(e) => {
          remember(e.target);
          if (!draft) step.current = typingStep();
          setDraft({ text: e.target.value, from: draft?.from ?? notes, saved: false });
        }}
        onBlur={() => {
          save();
          setDraft(null);
        }}
        onKeyDown={(e) => {
          if (e.key === 'Escape' && !e.nativeEvent.isComposing) onDone();
        }}
      />
    </section>
  );
}
