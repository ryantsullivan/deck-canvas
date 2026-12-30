import { useRef, useState, type ReactNode } from 'react';
import { Dialog } from 'radix-ui';
import { Search } from '@canvas/design/icons';

/** One thing to pick. */
export interface Option {
  id: string;
  /** Its name for a screen reader, when it shows no words of its own. */
  spoken?: string;
}

/** Pick one of a grid of things by typing; the arrow keys move over the ones found. */
export function Picker<T extends Option>({
  title,
  noun,
  hint,
  none,
  columns,
  start,
  find,
  show,
  about,
  className = '',
  keepFocus,
  onPick,
  onClose,
}: {
  /** What the dialog does, for screen readers. */
  title: string;
  /** What is picked, such as "Icon". */
  noun: string;
  hint: string;
  /** Said when nothing matches. */
  none: string;
  /** Options in a row, as `canvas.css` lays them out. */
  columns: number;
  /** The option to start on. */
  start?: string;
  find: (query: string) => T[];
  show: (option: T) => ReactNode;
  /** A line at the foot on the option being looked at. `show` has it too, for screen readers. */
  about?: (option: T) => string;
  className?: string;
  /** Leave the focus alone after a pick, for one that puts it somewhere itself. */
  keepFocus?: boolean;
  onPick: (option: T) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState('');
  const options = find(query);
  const [at, setAt] = useState(() =>
    Math.max(
      options.findIndex((o) => o.id === start),
      0,
    ),
  );
  const picked = useRef(false);
  // Where the keys were before the search field took them.
  const [before] = useState(() => document.activeElement);
  const idOf = (o: T) => `dk-option-${o.id}`;
  const pick = (option: T) => {
    picked.current = true;
    onClose();
    onPick(option);
  };
  const steps: Record<string, number> = { ArrowDown: columns, ArrowUp: -columns };
  // In a single column the side arrows stay with the text being typed.
  if (columns > 1) Object.assign(steps, { ArrowRight: 1, ArrowLeft: -1 });
  const keys = (e: React.KeyboardEvent) => {
    const here = options[at];
    if (e.key === 'Enter' && here) {
      e.preventDefault();
      pick(here);
    }
    const step = steps[e.key];
    if (!step) return;
    e.preventDefault();
    const next = options[at + step];
    if (!next) return;
    setAt(at + step);
    document.getElementById(idOf(next))?.scrollIntoView({ block: 'nearest' });
  };
  return (
    <Dialog.Root open onOpenChange={(open) => !open && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dc-dialog-overlay" />
        <Dialog.Content
          className={`dc-command ${className}`}
          aria-describedby={undefined}
          onOpenAutoFocus={() =>
            document.querySelector('.dk-options [aria-selected="true"]')?.scrollIntoView({
              block: 'nearest',
            })
          }
          onCloseAutoFocus={(e) => {
            e.preventDefault();
            if (!(keepFocus && picked.current) && before instanceof HTMLElement) before.focus();
          }}
        >
          <Dialog.Title className="dc-sr-only">{title}</Dialog.Title>
          <div className="dc-command-search">
            <Search size={16} aria-hidden="true" />
            <input
              className="dc-command-input"
              role="combobox"
              aria-label={noun}
              aria-expanded="true"
              aria-controls="dk-options"
              aria-activedescendant={options[at] ? idOf(options[at]) : undefined}
              placeholder={hint}
              autoFocus
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setAt(0);
              }}
              onKeyDown={keys}
            />
          </div>
          {options.length === 0 && (
            <p className="dc-command-empty" role="status">
              {none}
            </p>
          )}
          <div id="dk-options" className="dk-options" role="listbox" aria-label={`${noun}s`}>
            {options.map((option, i) => (
              <div
                key={option.id}
                id={idOf(option)}
                role="option"
                aria-selected={i === at}
                aria-label={option.spoken}
                onPointerMove={() => setAt(i)}
                onClick={() => pick(option)}
              >
                {show(option)}
              </div>
            ))}
          </div>
          {about && options[at] && (
            <p className="dk-options-about" aria-hidden="true">
              {about(options[at])}
            </p>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** Whether every word of a search is somewhere in a text. */
export function matches(query: string, text: string): boolean {
  const words = query.toLowerCase().split(/\s+/);
  const inside = text.toLowerCase();
  return words.every((word) => inside.includes(word));
}
