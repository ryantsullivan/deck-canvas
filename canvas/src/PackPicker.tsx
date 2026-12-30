import { useEffect, useState } from 'react';
import type { Deck } from './deck';
import { matches, Picker } from './Picker';

/** An installed brand pack, as `GET /api/deck/packs` lists it. */
export interface PackInfo {
  name: string;
  label: string;
  version: string;
  /** The colours that show it best. */
  colors: string[];
}

/** Pick the brand pack the deck is drawn with. */
export function PackPicker({
  used,
  onPick,
  onFailed,
  onClose,
}: {
  used: Deck['pack'];
  onPick: (pack: PackInfo) => void;
  onFailed: () => void;
  onClose: () => void;
}) {
  const [packs, setPacks] = useState<PackInfo[] | null>(null);
  useEffect(() => {
    let live = true;
    fetch('/api/deck/packs')
      .then((r) => (r.ok ? (r.json() as Promise<PackInfo[]>) : Promise.reject(new Error())))
      .then(
        (list) => live && setPacks(list),
        () => live && onFailed(),
      );
    return () => {
      live = false;
    };
    // Read once, when it opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  if (!packs) return null;
  const name = used?.name ?? 'neutral';
  const state = (p: PackInfo) => {
    if (p.name !== name) return '';
    const old = used?.version && used.version !== p.version;
    return old ? `In use, made with ${used.version}` : 'In use';
  };
  return (
    <Picker
      title="Change the brand pack"
      noun="Brand pack"
      hint="Search brand packs"
      none="No brand packs match."
      className="dk-packs"
      columns={1}
      start={name}
      find={(query) =>
        packs
          .filter((p) => matches(query, `${p.label} ${p.name}`))
          .map((p) => ({
            ...p,
            id: p.name,
            shown: p,
          }))
      }
      show={({ shown }) => (
        <>
          <span className="dk-pack-colors" aria-hidden="true">
            {shown.colors.map((color, i) => (
              <i key={i} style={{ background: color }} />
            ))}
          </span>
          <strong>{shown.label}</strong> <span>{shown.version}</span> <em>{state(shown)}</em>
        </>
      )}
      onPick={({ shown }) => onPick(shown)}
      onClose={onClose}
    />
  );
}
