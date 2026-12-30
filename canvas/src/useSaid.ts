import { useEffect, useState, useSyncExternalStore } from 'react';
import type { Model } from './model';
import type { Sources } from './sources';

/** Texts with the facts they cite filled in, kept up with `facts.json`. */
export function useSaid(model: Model, sources: Sources, texts: string[]): string[] {
  const version = useSyncExternalStore(sources.subscribe, sources.getVersion);
  // Read again when the citing texts change too, as a read that failed is not kept.
  const citing = texts.filter((t) => t.includes('{{fact:')).join('\n');
  const [facts, setFacts] = useState<{ file: unknown }>();
  useEffect(() => {
    if (!citing) return;
    let live = true;
    void sources.facts().then((file) => live && setFacts({ file }));
    return () => {
      live = false;
    };
  }, [citing, sources, version]);
  return citing && facts ? model.say(texts, facts.file) : texts;
}

/** Keep the facts read while they are `cited`, and draw again when they come or change. */
export function useFacts(sources: Sources, cited: boolean) {
  const version = useSyncExternalStore(sources.subscribe, sources.getVersion);
  const [, setRead] = useState({});
  useEffect(() => {
    if (!cited) return;
    let live = true;
    void sources.facts().then(() => live && setRead({}));
    return () => {
      live = false;
    };
  }, [cited, sources, version]);
}
