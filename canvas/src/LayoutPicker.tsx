import { useMemo } from 'react';
import type { Slide } from './deck';
import type { Model } from './model';
import { sampled } from './samples';
import { matches, Picker } from './Picker';
import { SlideView } from './SlideView';
import type { Sources } from './sources';

/** Pick one of the pack's layouts, each shown with the slide's own content in it. */
export function LayoutPicker({
  model,
  sources,
  slide,
  title,
  keepFocus,
  onPick,
  onClose,
}: {
  model: Model;
  sources: Sources;
  slide: Slide;
  title: string;
  /** Leave the focus alone after a pick, for one that puts it somewhere itself. */
  keepFocus?: boolean;
  /** The slide in the layout that was picked. */
  onPick: (slide: Slide) => void;
  onClose: () => void;
}) {
  const layouts = useMemo(
    () =>
      model.layouts().flatMap((l) => {
        try {
          const made = model.relayout(slide, l.name);
          return [
            {
              ...l,
              id: l.name,
              made,
              preview: sampled(made, l.name, model.zones(l.name)),
            },
          ];
        } catch {
          // Someone changed the slide to one this version cannot read while the picker is open.
          return [];
        }
      }),
    [model, slide],
  );
  return (
    <Picker
      title={title}
      keepFocus={keepFocus}
      noun="Layout"
      hint="Search layouts, such as exhibit or timeline"
      none="No layouts match."
      className="dk-layouts"
      columns={3}
      start={slide.layout}
      find={(query) => {
        const found = layouts.filter((l) =>
          matches(query, `${l.label} ${l.name.replaceAll('-', ' ')} ${l.use}`),
        );
        // The ones with the words in their name come first.
        const named = found.filter((l) => matches(query, l.label));
        return [...named, ...found.filter((l) => !named.includes(l))];
      }}
      show={(l) => (
        <>
          <SlideView model={model} sources={sources} slide={l.preview} width={280} glance />
          <strong>{l.label}</strong> <span className="dc-sr-only">{l.use}</span>
        </>
      )}
      about={(l) => l.use}
      onPick={(l) => onPick(l.made)}
      onClose={onClose}
    />
  );
}
