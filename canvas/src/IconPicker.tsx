import type { Model } from './model';
import { Picker } from './Picker';

/** Pick an icon by typing what it shows. */
export function IconPicker({
  model,
  onPick,
  onClose,
}: {
  model: Model;
  onPick: (icon: string) => void;
  onClose: () => void;
}) {
  return (
    <Picker
      title="Insert an icon"
      noun="Icon"
      hint="Search icons, such as shield or chart"
      none="No icons match."
      className="dk-icons"
      columns={10}
      find={(query) =>
        model
          .icons(query)
          .map(({ name, path }) => ({ id: name, spoken: name.replaceAll('-', ' '), path }))
      }
      show={({ spoken, path }) => (
        <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
          <title>{spoken}</title>
          <path d={path} />
        </svg>
      )}
      // The new icon has the focus.
      keepFocus
      onPick={(icon) => onPick(icon.id)}
      onClose={onClose}
    />
  );
}
