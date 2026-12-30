import { useEffect, useState } from 'react';

/**
 * While the canvas has stopped, a link would lead to the browser's own error and take the work that is
 * not saved yet off the screen. So it leads nowhere until then. True once the person pressed one.
 */
export function useStay(stopped: boolean): boolean {
  const [held, setHeld] = useState(false);
  useEffect(() => {
    if (!stopped) return;
    const press = (e: MouseEvent) => {
      const link = e.target instanceof Element && e.target.closest<HTMLAnchorElement>('a[href]');
      // One to a place on the page still goes there.
      if (!link || link.getAttribute('href')!.startsWith('#')) return;
      e.preventDefault();
      setHeld(true);
    };
    document.addEventListener('click', press, true);
    return () => {
      document.removeEventListener('click', press, true);
      setHeld(false);
    };
  }, [stopped]);
  return held;
}
