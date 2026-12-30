import { useMemo, useState } from 'react';
import type { Slide } from './deck';
import { PAGE_H, PAGE_W } from './edit';
import { boxesOn } from './drawn';
import type { Model, Rendered } from './model';
import { changedOn } from './review';
import { SlideView } from './SlideView';
import type { Sources } from './sources';

/** The slide as Claude suggests it, below the slide as it is, with what would change marked on it. */
export function Suggested({
  model,
  sources,
  was,
  meant,
  slide,
  label,
}: {
  model: Model;
  sources: Sources;
  was: Slide;
  /** The change the person went to. */
  meant?: string;
  slide: Slide;
  label: string;
}) {
  const [drawn, setDrawn] = useState<Rendered | null>(null);
  const changed = useMemo(() => changedOn(was, slide), [was, slide]);
  const boxes = drawn ? [...boxesOn(slide, drawn)] : [];
  const marked = boxes.filter(([id]) => changed.has(id));
  return (
    <figure className="dk-suggested">
      <figcaption>As suggested</figcaption>
      <div className="dk-marked">
        <SlideView
          model={model}
          sources={sources}
          slide={slide}
          width={1280}
          label={label}
          onRendered={setDrawn}
        />
        {marked.map(([id, box]) => (
          <span
            key={id}
            className="dk-mark"
            data-meant={meant === `element:${id}` || undefined}
            aria-hidden="true"
            style={{
              left: `${(box.x / PAGE_W) * 100}%`,
              top: `${(box.y / PAGE_H) * 100}%`,
              width: `${(box.w / PAGE_W) * 100}%`,
              height: `${(box.h / PAGE_H) * 100}%`,
            }}
          />
        ))}
      </div>
    </figure>
  );
}
