// Slide files as the tests read and change them: plain HTML, one element to a line.
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

export const slideFile = (root: string, id: string, deck = 'sample.deck') =>
  join(root, deck, 'slides', `${id}.html`);

export const readSlide = (root: string, id: string) => readFileSync(slideFile(root, id), 'utf8');

/** Change a slide's file, as a git pull or another program would. */
export function editSlide(root: string, id: string, change: (html: string) => string) {
  const was = readSlide(root, id);
  const now = change(was);
  if (now === was) throw new Error(`Nothing changed in ${id}.html`);
  writeFileSync(slideFile(root, id), now);
}

/** Give the element with an id one more attribute. */
export const withAttr = (id: string, attr: string) => (html: string) =>
  html.replace(`id="${id}"`, `id="${id}" ${attr}`);

/** Put markup at the end of the slide. */
export const adding = (markup: string) => (html: string) =>
  html.replace(/<\/section>\s*$/, `${markup}\n</section>\n`);
