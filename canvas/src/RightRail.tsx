// The rail beside the slide: properties, comments and suggestions. On a narrow window there is no
// room beside the slide, so it opens over it from a button.
import { useCallback, useEffect, useSyncExternalStore, type ReactNode } from 'react';
import { PanelToggle, Rail, SidePanel } from '@canvas/design';

// The width where the slide would get less than about half of the window. canvas.css has it too.
export const narrow = window.matchMedia('(max-width: 1120px)');
/** Whether the window fits a size, which can change while the page is open. */
export function useMedia(query: MediaQueryList): boolean {
  const watch = useCallback(
    (changed: () => void) => {
      query.addEventListener('change', changed);
      return () => query.removeEventListener('change', changed);
    },
    [query],
  );
  return useSyncExternalStore(watch, () => query.matches);
}

export function RightRail({
  waiting,
  open,
  onOpen,
  onClosed,
  notes,
  children,
}: {
  /** How many suggestions and open comments this slide has, for the button. */
  waiting: number;
  /** Whether it is open over the slide, on a narrow window. */
  open: boolean;
  onOpen: (open: boolean) => void;
  /** It closed over the slide, and nothing else took the keys. */
  onClosed: () => void;
  /** What the page has to say, such as why something was not done. It shows with the panel closed. */
  notes: ReactNode;
  children: ReactNode;
}) {
  const panel = useMedia(narrow);
  // In a wide window it is beside the slide. Narrow again, it stays closed: it would take the keys.
  useEffect(() => {
    if (!panel && open) onOpen(false);
  }, [panel, open, onOpen]);
  return (
    <Rail side="right" label="Properties, comments and suggestions">
      <div className="dk-page-notes">{notes}</div>
      <SidePanel
        id="dk-details"
        mode={panel ? 'panel' : 'rail'}
        title="Details"
        open={open}
        onClose={() => {
          onOpen(false);
          // A press on the bar over the selection closes it, and takes no focus itself.
          setTimeout(() => {
            if (document.activeElement === document.body) onClosed();
          });
        }}
      >
        {children}
      </SidePanel>
      {panel && !open && (
        <PanelToggle
          label="Details"
          count={waiting}
          expanded={open}
          controls="dk-details"
          onClick={() => onOpen(true)}
        />
      )}
    </Rail>
  );
}
