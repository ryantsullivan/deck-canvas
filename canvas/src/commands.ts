// The commands of the canvas, with their pictures. How keys, menus and the command menu work with them
// is shared by every canvas, in '@canvas/design'.
import { offer as plain, type Command, type MenuEntry } from '@canvas/design';
import { iconOf } from './icons';

export type { Command };

/** An entry of a menu with the picture it has everywhere. */
export const pictured = <T extends MenuEntry>(entry: T): T => ({
  icon: iconOf(entry.id),
  ...entry,
});

/** One thing a menu offers where it is, which is in no list of commands and has no key. */
export const offer = (id: string, title: string, run: () => void, enabled = true): Command =>
  plain(id, title, run, { icon: iconOf(id), enabled });
