import { useEffect, useId, useRef, useState, useSyncExternalStore } from 'react';
import type { Slide } from './deck';
import type { Model, Rendered } from './model';
import type { Sources } from './sources';
import { soon, useTurn } from './turns';

type Props = Parameters<typeof SlideView>[0];

/** A slide among many, which is drawn once it comes near the view or the page has nothing else to do. */
export function SlideThumb(props: Props) {
  const at = useRef<HTMLDivElement>(null);
  const on = useTurn(at);
  if (on) return <SlideView {...props} calm />;
  return <div ref={at} className="dk-slide" aria-hidden="true" data-slide={props.slide.id} />;
}

/** One slide, laid out and drawn in the page by the deck model. */
export function SlideView({
  model,
  sources,
  slide,
  width,
  label,
  glance = false,
  calm = false,
  onRendered,
}: {
  model: Model;
  sources: Sources;
  slide: Slide;
  width: number;
  /** What a screen reader calls it; nothing where the control around it says it all. */
  label?: string;
  /** Shown for a moment, so live blocks are drawn at a size they have already. */
  glance?: boolean;
  /** Small beside the slide itself, so a change is drawn there first. */
  calm?: boolean;
  /** Called with each drawing, for picking and outlines. */
  onRendered?: (drawn: Rendered) => void;
}) {
  const [svg, setSvg] = useState<string | null>(null);
  const before = useRef(false);
  // A CSV or module changed on disk redraws the slide.
  const files = useSyncExternalStore(sources.subscribe, sources.getVersion);
  const scope = useId().replace(/\W/g, '');
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    const draw = async () => {
      try {
        const read = await sources.read(model.needs(slide));
        // Where everything is takes longer to say, so it is left out where nobody asks.
        const once = (given: Parameters<Model['render']>[2]) => {
          if (!onRendered) return { out: model.picture(slide, width, given, scope) };
          const whole = model.render(slide, width, given, scope);
          return { out: whole, whole };
        };
        let { out, whole } = once(read);
        // Embeds are placed first, since a block is drawn at the size of its frame.
        const blocks = sources.readBlocks(out.embeds, glance);
        if (Object.keys(blocks).length > 0) ({ out, whole } = once({ ...read, blocks }));
        if (live) {
          before.current = true;
          setSvg(out.svg);
          setProblem(null);
          if (whole) onRendered?.(whole);
        }
      } catch (e) {
        if (live) setProblem(e instanceof Error ? e.message : String(e));
      }
    };
    const stop = calm && before.current ? soon(() => void draw()) : void draw();
    return () => {
      live = false;
      stop?.();
    };
  }, [model, sources, slide, width, files, scope, glance, calm, onRendered]);
  if (problem) {
    return (
      <div className="dk-slide dk-slide-problem">This slide could not be drawn: {problem}</div>
    );
  }
  return (
    <div
      className="dk-slide"
      {...(label ? { role: 'img', 'aria-label': label } : { 'aria-hidden': true })}
      data-slide={slide.id}
      // The SVG comes from our own renderer, which writes no scripts or external references.
      dangerouslySetInnerHTML={svg !== null ? { __html: svg } : undefined}
    />
  );
}
