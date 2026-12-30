import { typesIn } from '@canvas/design';
import { useEffect, useRef } from 'react';
import { readClip, writeClip, type Clip } from './clipboard';
import { gridOf } from './cells';
import { pictureFiles } from './insert';
import { markupFrom } from './rich';

/** What was pasted: something copied from a deck, pictures, or text. */
export interface Pasted {
  clip?: Clip;
  pictures?: File[];
  /** In the light markup, with its bullets and bold. */
  text?: string;
  /** The rows of the text, when it is cells. */
  rows?: string[][];
}

interface Handlers {
  /** What to copy, or null for nothing. */
  copy: () => Clip | null;
  /** Take away what was just copied. */
  cut: () => void;
  paste: (pasted: Pasted) => void;
}

/**
 * Whether a clipboard event is about the slide: not a field, a dialog, or words picked elsewhere on
 * the page while the slide and the filmstrip do not have the keys.
 */
function onSlide(e: ClipboardEvent): boolean {
  const target = e.target instanceof Element ? e.target : null;
  if (typesIn(target) || target?.closest('[role="dialog"]')) return false;
  if (e.type === 'paste' || getSelection()?.isCollapsed !== false) return true;
  return !!document.activeElement?.closest('.dk-editor, .dk-filmstrip');
}

/** Answer the browser's copy, cut and paste while the person is on the slide or the filmstrip. */
export function useClipboard(handlers: Handlers) {
  const latest = useRef(handlers);
  latest.current = handlers;
  useEffect(() => {
    const take = (e: ClipboardEvent) => {
      const clip = onSlide(e) && e.clipboardData ? latest.current.copy() : null;
      if (!clip) return;
      e.preventDefault();
      writeClip(e.clipboardData!, clip);
      if (e.type === 'cut') latest.current.cut();
    };
    const paste = (e: ClipboardEvent) => {
      const data = e.clipboardData;
      if (!data || !onSlide(e)) return;
      const [html, text] = [data.getData('text/html'), data.getData('text/plain')];
      const pictures = pictureFiles(data);
      if (!html.trim() && pictures.length === 0 && !text.trim()) return;
      e.preventDefault();
      latest.current.paste(pasted(html, pictures, text));
    };
    addEventListener('copy', take);
    addEventListener('cut', take);
    addEventListener('paste', paste);
    return () => {
      removeEventListener('copy', take);
      removeEventListener('cut', take);
      removeEventListener('paste', paste);
    };
  }, []);
}

/**
 * Words win over the picture of them that spreadsheets and word processors add. A picture on its
 * own may come with its name or address as text, but not with a page of HTML around that text.
 */
function pasted(html: string, pictures: File[], text: string): Pasted {
  const clip = readClip(html);
  if (clip) return { clip };
  const words = new DOMParser().parseFromString(html, 'text/html').body.textContent?.trim();
  if (!text.trim() || (pictures.length > 0 && !words)) return { pictures };
  return { text: markupFrom(html) ?? text, rows: gridOf(text, html) ?? undefined };
}

/** Read the clipboard for a paste chosen from the menu; throws when the browser does not allow it. */
export async function readClipboard(): Promise<Pasted> {
  const pictures: File[] = [];
  let [html, text] = ['', ''];
  for (const item of await navigator.clipboard.read()) {
    for (const type of item.types) {
      const blob = await item.getType(type);
      if (type === 'text/html') html = await blob.text();
      else if (type === 'text/plain') text = await blob.text();
      else if (type.startsWith('image/')) pictures.push(new File([blob], 'image.png', { type }));
    }
  }
  return pasted(html, pictures, text);
}
