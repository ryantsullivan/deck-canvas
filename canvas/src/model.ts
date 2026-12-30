// The deck model, run in the page as WebAssembly (crates/deck-wasm): one JSON call over plain
// memory. The page lays out and draws each slide with the code the tools and exports use.
import type { Deck, Slide } from './deck';
import type { Box } from './edit';
import type { Block, Embed } from './blocks';
import type { Needs, Read } from './sources';
import type { Review, Settled, Suggestion } from './review';
// A hashed asset, so a browser never keeps an older model after the plugin updates.
import wasmUrl from './generated/deck.wasm?url';

interface Exports {
  memory: WebAssembly.Memory;
  alloc(len: number): number;
  dealloc(ptr: number, len: number): void;
  call(ptr: number, len: number): bigint;
  font(ptr: number, len: number): number;
}

export interface Rendered {
  svg: string;
  items: {
    id: string;
    rect: Box;
    /** The place a table was given, when its rows take another height. */
    place?: Box;
    /** The widths of a table's columns and the heights of its rows. */
    columns?: number[];
    aligns?: ('left' | 'center' | 'right')[];
    rows?: number[];
    /** The cells of a table with looks of its own, each with how its words are set. */
    cells?: {
      row: number;
      column: number;
      down: number;
      across: number;
      rect: Box;
      look: Look;
    }[];
    /** It is a box, and what it holds comes after it. */
    holds?: true;
    /** Which way a box puts what it holds one after another. */
    order?: 'row' | 'column' | 'grid' | null;
    /** A box that shows: it has a fill or a line all round. */
    card?: boolean;
    /** The named parts of a diagram, and its labels. */
    parts?: Spotted[];
    labels?: (Spotted & { look: Pick<Look, 'size' | 'bold' | 'align'> })[];
    /** The corners of a connector's line. */
    points?: [number, number][];
  }[];
  /** What each group holds, however deep, by the group's id. */
  inside: Record<string, Rendered['items']>;
  /** The corners of every connector's line by its id, inside groups too. */
  lines: Record<string, [number, number][]>;
  /** How the text of every text and shape is set, by its id, inside groups too. */
  looks: Record<string, Look>;
  notes: string[];
  /** The page inside the margins of the house style. */
  room: Box;
  /** The live blocks of other canvases, inside groups too, each with its frame's size in pixels. */
  embeds: Embed[];
}

/** A part or a label of a diagram, by its id in the drawing module, and where it is. */
export interface Spotted {
  id: string;
  /** The name of a part, or the words of a label. */
  text: string;
  rect: Box;
}

/** How the words of a tag are set; for a mark, the room it takes. */
export interface TagLook {
  size?: number;
  color?: string;
  weight?: number;
  italic?: boolean;
  w?: number;
}

/** How text is set: its size is in points. */
export interface Look {
  font: string;
  size: number;
  color: string;
  bold: boolean;
  /** The next ones are only there for words that stand in rows, columns and grids. */
  weight?: number;
  italic?: boolean;
  /** Room added between letters, in points. */
  spacing?: number;
  /** What a box of rows, columns or words is filled with. */
  fill?: string;
  /** In capitals. */
  raised?: boolean;
  /** The height of a line, where its letters stand in it, and the room between paragraphs, in ems. */
  line?: number;
  base?: number;
  gap?: number;
  /** How far in the words of a first bullet are, in inches. */
  step?: number | null;
  /** The words of each tag, or how wide a mark is in inches, by its number in the text. */
  tags?: Record<string, TagLook>;
  align: 'left' | 'center' | 'right';
  anchor: 'top' | 'middle' | 'bottom';
  /** Where its lines are set on the page, in inches; none for a label of a diagram. */
  frame?: Box;
  /** How many lines run past the end of that. */
  over?: number;
}

/** A zone of a layout, and how the text in it is set. */
export interface Zone extends Pick<Look, 'align' | 'anchor'> {
  name: string;
  /** The pack's name for how its words look. */
  role: string;
  rect: Box;
}

/** A layout to pick: the name people see, and when to use it. */
export interface LayoutInfo {
  name: string;
  label: string;
  use: string;
}

/** The brand pack's colours and type scale, each value by its token. */
export interface ThemeTokens {
  colors: [string, string][];
  sizes: [string, number][];
}

/** A knob Claude made for the deck: one move changes every place it binds. */
export interface Tweak {
  id: string;
  label: string;
  control:
    | { kind: 'slider'; min: number; max: number; step?: number; unit?: string }
    | { kind: 'toggle' }
    | { kind: 'choice'; options: string[] };
  /** Null when the deck holds none of its values, such as a size left to the layout. */
  value: number | boolean | string | null;
  /** The slides it changes, by id. */
  reach: string[];
  /** Whether it takes whole numbers only. */
  whole: boolean;
}

/** Facts by key: as they are written in text, and as a chart draws them. */
export type Said = Record<string, { text: string; value: unknown }>;

export class Model {
  private lost = new WeakMap<Slide, boolean>();

  private constructor(private readonly wasm: Exports) {}

  static async load(url: string = wasmUrl): Promise<Model> {
    const response = await fetch(url);
    if (!response.ok) throw new Error(`The deck model could not be loaded (${response.status}).`);
    const { instance } = await WebAssembly.instantiateStreaming(response, {});
    return new Model(instance.exports as unknown as Exports);
  }

  /**
   * This model drawing with another brand pack, as `GET /api/deck/pack` gives it, or with the neutral
   * one. It is a new object, so what was drawn with the old pack is drawn again; the old one is not
   * used any more.
   */
  withPack(pack: object | null): Model {
    this.call({ op: 'pack', pack });
    return new Model(this.wasm);
  }

  /** Measure text on this font file from now on. The page and the engine then break lines alike. */
  addFont(file: ArrayBuffer): void {
    const ptr = this.wasm.alloc(file.byteLength);
    new Uint8Array(this.wasm.memory.buffer, ptr, file.byteLength).set(new Uint8Array(file));
    this.wasm.font(ptr, file.byteLength);
    this.wasm.dealloc(ptr, file.byteLength);
  }

  /** Stop measuring on a face that no pack here has any more. */
  forgetFont(face: { family: string; weight: number; italic: boolean }): void {
    const { family, weight, italic } = face;
    this.call({ op: 'forget', family, weight, italic });
  }

  private call<T>(request: object): T {
    const bytes = new TextEncoder().encode(JSON.stringify(request));
    const ptr = this.wasm.alloc(bytes.length);
    new Uint8Array(this.wasm.memory.buffer, ptr, bytes.length).set(bytes);
    const packed = this.wasm.call(ptr, bytes.length);
    this.wasm.dealloc(ptr, bytes.length);
    const out = Number(packed >> 32n);
    const len = Number(packed & 0xffffffffn);
    const text = new TextDecoder().decode(new Uint8Array(this.wasm.memory.buffer, out, len));
    this.wasm.dealloc(out, len);
    const answer = JSON.parse(text) as { ok?: T; error?: string };
    if (answer.error !== undefined) throw new Error(answer.error);
    return answer.ok as T;
  }

  needs(slide: Slide): Needs {
    return this.call({ op: 'needs', slide });
  }

  /** Texts with the facts they cite, as a reader sees them. */
  say(texts: string[], facts: unknown): string[] {
    return this.call({ op: 'say', texts, facts });
  }

  /** What each fact says in words, and its value in a chart. */
  facts(facts: unknown): Said {
    return this.call({ op: 'facts', facts });
  }

  render(
    slide: Slide,
    width: number,
    read: Read & { blocks?: Record<string, Block> },
    /** Starts the ids inside the drawing, so two drawings of a slide on one page share none. */
    scope = '',
  ): Rendered {
    return this.call({ op: 'render', slide, width, ...read, scope });
  }

  /** Only the drawing of a slide, for where nothing in it can be picked. */
  picture(
    slide: Slide,
    width: number,
    read: Read & { blocks?: Record<string, Block> },
    scope = '',
  ): Pick<Rendered, 'svg' | 'embeds'> {
    return this.call({ op: 'render', slide, width, ...read, scope, bare: true });
  }

  /** The slide with these top-level elements in one new group, everything where it is drawn. */
  group(slide: Slide, ids: string[], id: string): Slide {
    return this.call({ op: 'group', slide, ids, id });
  }

  /** The slide with these groups taken apart, and the ids of what they held. */
  ungroup(slide: Slide, ids: string[]): { slide: Slide; freed: string[] } {
    return this.call({ op: 'ungroup', slide, ids });
  }

  /** The zones of a layout, by name, and where they are. */
  zones(layout: string): Zone[] {
    return this.call({ op: 'zones', layout });
  }

  /** The pack's layouts, in the order of its catalog. */
  layouts(): LayoutInfo[] {
    return this.call({ op: 'layouts' });
  }

  /** The ids of the slides that have something in a zone the pack's layouts lack, so it is not drawn. */
  homeless(slides: Slide[]): string[] {
    // A slide that did not change is the same object, so each is asked about once.
    const fresh = slides.filter((s) => !this.lost.has(s));
    if (fresh.length > 0) {
      const lost = new Set(this.call<string[]>({ op: 'homeless', slides: fresh }));
      for (const s of fresh) this.lost.set(s, lost.has(s.id));
    }
    return slides.filter((s) => this.lost.get(s)).map((s) => s.id);
  }

  /** The slide in another layout: its content in the new zones, a placeholder in each empty one. */
  relayout(slide: Slide, layout: string): Slide {
    return this.call({ op: 'relayout', slide, layout });
  }

  theme(): ThemeTokens {
    return this.call({ op: 'theme' });
  }

  /** The icons that best match some words, each with its path in a 24 by 24 box. */
  icons(query: string): { name: string; path: string }[] {
    return this.call({ op: 'icons', query });
  }

  /** What each suggestion changes, and each slide as it would be. */
  review(deck: Deck, slides: Slide[], suggestions: Suggestion[]): Review[] {
    return this.call({ op: 'review', deck, slides, suggestions });
  }

  /** The deck's knobs, each where it stands now. */
  tweaks(deck: Deck, slides: Slide[]): Tweak[] {
    return this.call({ op: 'tweaks', deck, slides });
  }

  /** Move a knob: the slides it changes, and the deck's knobs to keep. */
  tweak(
    deck: Deck,
    slides: Slide[],
    id: string,
    value: Tweak['value'],
  ): { slides: Slide[]; tweaks: unknown } {
    return this.call({ op: 'tweak', deck, slides, id, value });
  }

  /** Take or leave suggestions; the answer is what to write into the deck. */
  settle(
    deck: Deck,
    slides: Slide[],
    suggestions: Suggestion[],
    accept: boolean,
    key?: string,
    others: Suggestion[] = [],
  ): Settled {
    return this.call({ op: 'settle', deck, slides, suggestions, accept, key, others });
  }
}
