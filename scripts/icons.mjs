// Writes crates/deck-model/assets/icons.txt, the icons a slide can use: one line per icon, its name
// and its outline as one SVG path (M, L, C, Q and Z) in a 24 by 24 box, or `=` and the name it is another name for.
// The icons are Lucide's (packs/neutral/icons/LICENSE.txt, which ships with the plugin), from the version the design system pins.
// Run it again after a design sync moves that version: node scripts/icons.mjs
import {
  copyFileSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  writeFileSync,
} from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const root = join(import.meta.dirname, '..');
const lucide = realpathSync(join(root, 'vendor/canvas-design/node_modules/lucide-react'));
const dir = join(lucide, 'dist/esm/icons');

/** An SVG arc from one point to another as cubic curves, each at most a quarter turn (SVG 1.1, F.6). */
function arc(x1, y1, rx, ry, turn, large, sweep, x2, y2) {
  if (!rx || !ry || (x1 === x2 && y1 === y2)) return [[x1, y1, x2, y2, x2, y2]];
  const phi = (turn * Math.PI) / 180;
  const [cos, sin] = [Math.cos(phi), Math.sin(phi)];
  const [hx, hy] = [(x1 - x2) / 2, (y1 - y2) / 2];
  const [px, py] = [cos * hx + sin * hy, cos * hy - sin * hx];
  const grow = Math.max(1, Math.sqrt((px / rx) ** 2 + (py / ry) ** 2));
  rx *= grow;
  ry *= grow;
  const under = (rx * ry) ** 2 / ((rx * py) ** 2 + (ry * px) ** 2) - 1;
  const k = (large === sweep ? -1 : 1) * Math.sqrt(Math.max(0, under));
  const [ux, uy] = [(k * rx * py) / ry, (-k * ry * px) / rx];
  const [cx, cy] = [cos * ux - sin * uy + (x1 + x2) / 2, sin * ux + cos * uy + (y1 + y2) / 2];
  const start = Math.atan2((py - uy) / ry, (px - ux) / rx);
  let sweepBy = Math.atan2((-py - uy) / ry, (-px - ux) / rx) - start;
  if (sweep && sweepBy < 0) sweepBy += 2 * Math.PI;
  if (!sweep && sweepBy > 0) sweepBy -= 2 * Math.PI;
  const steps = Math.ceil(Math.abs(sweepBy) / (Math.PI / 2) - 1e-9);
  const by = sweepBy / steps;
  const reach = (4 / 3) * Math.tan(by / 4);
  const at = (x, y) => [cx + cos * rx * x - sin * ry * y, cy + sin * rx * x + cos * ry * y];
  return Array.from({ length: steps }, (_, i) => {
    const [a, b] = [start + i * by, start + (i + 1) * by];
    const first = at(Math.cos(a) - reach * Math.sin(a), Math.sin(a) + reach * Math.cos(a));
    const second = at(Math.cos(b) + reach * Math.sin(b), Math.sin(b) - reach * Math.cos(b));
    return [...first, ...second, ...(i === steps - 1 ? [x2, y2] : at(Math.cos(b), Math.sin(b)))];
  });
}

const ARITY = { M: 2, L: 2, H: 1, V: 1, C: 6, S: 4, Q: 4, T: 2, A: 7, Z: 0 };

/** Path data written out with M, L, C, Q and Z alone, all absolute, which is what the model reads. */
function plain(d) {
  let out = '';
  let [x, y, sx, sy] = [0, 0, 0, 0];
  let closed = false; // Drawing on after Z starts a new part, which PowerPoint wants said.
  let before = null; // The last curve's second control point, for S and T.
  const put = (command, ...n) => {
    out += command + n.map((v) => String(Math.round(v * 100) / 100)).join(' ');
  };
  for (const [, letter, rest] of d.matchAll(/([a-df-z])([^a-df-z]*)/gi)) {
    let command = letter.toUpperCase();
    const relative = letter !== command;
    if (command === 'Z') {
      out += 'Z';
      closed = true;
      [x, y] = [sx, sy];
      continue;
    }
    // The two flags of an arc may be written with nothing between them and what follows.
    const n = [];
    const number = /[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/iy;
    for (let i = 0; i < rest.length;) {
      const flag = command === 'A' && [3, 4].includes(n.length % 7) && /[01]/.test(rest[i]);
      number.lastIndex = i;
      const got = flag ? rest[i] : number.exec(rest)?.[0];
      if (got) n.push(Number(got));
      i += got ? got.length : 1;
    }
    for (let i = 0; i < n.length; i += ARITY[command]) {
      const a = n.slice(i, i + ARITY[letter.toUpperCase()]);
      const [ox, oy] = relative ? [x, y] : [0, 0];
      const p = (k) => [a[k] + ox, a[k + 1] + oy];
      const mirrored = before ? [2 * x - before[0], 2 * y - before[1]] : [x, y];
      let control = null;
      if (closed && command !== 'M') put('M', x, y);
      closed = false;
      if (command === 'M') {
        [x, y] = [sx, sy] = p(0);
        put('M', x, y);
        command = 'L'; // Pairs after a move are lines.
      } else if (command === 'A') {
        const end = p(5);
        for (const c of arc(x, y, a[0], a[1], a[2], a[3], a[4], ...end)) put('C', ...c);
        [x, y] = end;
      } else if (command === 'C' || command === 'S') {
        const first = command === 'C' ? p(0) : mirrored;
        control = p(command === 'C' ? 2 : 0);
        const end = p(command === 'C' ? 4 : 2);
        put('C', ...first, ...control, ...end);
        [x, y] = end;
      } else if (command === 'Q' || command === 'T') {
        control = command === 'Q' ? p(0) : mirrored;
        const end = p(command === 'Q' ? 2 : 0);
        put('Q', ...control, ...end);
        [x, y] = end;
      } else {
        if (command === 'H') x = a[0] + ox;
        else if (command === 'V') y = a[0] + oy;
        else [x, y] = p(0);
        put('L', x, y);
      }
      before = control;
    }
  }
  return out;
}

/** An SVG shape as path data that starts with an absolute move, so shapes can share one path. */
function data([tag, a]) {
  const n = (v) => Number(v ?? 0);
  const ellipse = (cx, cy, rx, ry) =>
    `M${cx - rx} ${cy}a${rx} ${ry} 0 1 0 ${2 * rx} 0a${rx} ${ry} 0 1 0 ${-2 * rx} 0z`;
  switch (tag) {
    case 'path':
      return a.d;
    case 'circle': {
      // A solid circle, all of them small: a point in the middle, whose round ends fill the ring.
      const dot = a.fill ? `M${a.cx} ${a.cy}h.01` : '';
      return ellipse(n(a.cx), n(a.cy), n(a.r), n(a.r)) + dot;
    }
    case 'ellipse':
      return ellipse(n(a.cx), n(a.cy), n(a.rx), n(a.ry));
    case 'line':
      return `M${a.x1} ${a.y1}L${a.x2} ${a.y2}`;
    case 'polyline':
    case 'polygon':
      return `M${a.points}${tag === 'polygon' ? 'z' : ''}`;
    case 'rect': {
      const [x, y, w, h] = [n(a.x), n(a.y), n(a.width), n(a.height)];
      const [rx, ry] = [n(a.rx ?? a.ry), n(a.ry ?? a.rx)];
      if (!rx) return `M${x} ${y}h${w}v${h}h${-w}z`;
      const arc = (dx, dy) => `a${rx} ${ry} 0 0 1 ${dx} ${dy}`;
      const [iw, ih] = [w - 2 * rx, h - 2 * ry];
      return `M${x + rx} ${y}h${iw}${arc(rx, ry)}v${ih}${arc(-rx, ry)}h${-iw}${arc(-rx, -ry)}v${-ih}${arc(rx, -ry)}z`;
    }
    default:
      throw new Error(`An icon uses <${tag}>, which this script does not read.`);
  }
}

const lines = [];
for (const file of readdirSync(dir).filter((f) => f.endsWith('.mjs') && f !== 'index.mjs')) {
  const name = file.slice(0, -4);
  const other = /from '\.\/([a-z0-9-]+)\.mjs'/.exec(readFileSync(join(dir, file), 'utf8'));
  if (other) {
    lines.push(`${name}\t=${other[1]}`);
    continue;
  }
  const { __iconData } = await import(pathToFileURL(join(dir, file)).href);
  lines.push(`${name}\t${__iconData.node.map((shape) => plain(data(shape))).join('')}`);
}
// Byte order, which the reader searches by.
lines.sort((a, b) => (a.split('\t')[0] < b.split('\t')[0] ? -1 : 1));
writeFileSync(join(root, 'crates/deck-model/assets/icons.txt'), lines.join('\n') + '\n');
mkdirSync(join(root, 'packs/neutral/icons'), { recursive: true });
copyFileSync(join(lucide, 'LICENSE'), join(root, 'packs/neutral/icons/LICENSE.txt'));
console.log(`${lines.length} icons`);
