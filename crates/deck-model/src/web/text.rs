//! Words measured on the real font files and broken into lines the way a browser does it.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use unicode_linebreak::{BreakOpportunity, linebreaks};

use crate::fonts::{self, Cut};
use crate::web::css::{Align, Type, VAlign};

/// Stands in the text for a box inside a line.
pub const BOX: char = '\u{fffc}';

/// One face with the words measured in it, in ems.
struct Face {
    cut: Cut,
    words: HashMap<String, f32>,
}

/// The faces in use, by family, weight and slant, as long as no font comes or goes.
#[derive(Default)]
struct Faces {
    turn: u64,
    known: HashMap<(Rc<str>, u16, bool), Face>,
}

thread_local! {
    static FACES: RefCell<Faces> = RefCell::default();
}

/// The most measured words kept for a face.
const KEPT: usize = 20_000;

/// Run something on the face that words are set in.
fn on<T>(t: &Type, run: impl FnOnce(&mut Face) -> T) -> T {
    FACES.with_borrow_mut(|faces| {
        let turn = fonts::turn();
        if faces.turn != turn {
            faces.known.clear();
            faces.turn = turn;
        }
        let new = || Face { cut: fonts::cut(&t.family, t.weight, t.italic), words: HashMap::new() };
        run(faces.known.entry((t.family.clone(), t.weight, t.italic)).or_insert_with(new))
    })
}

/// The width of a stretch of one style.
pub fn width(text: &str, t: &Type) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let upper;
    let shown = if t.upper {
        upper = raised(text);
        &upper
    } else {
        text
    };
    let ems = on(t, |face| {
        if let Some(ems) = face.words.get(shown) {
            return *ems;
        }
        let ems = face.cut.ems(shown) as f32;
        if face.words.len() > KEPT {
            face.words.clear();
        }
        face.words.insert(shown.into(), ems);
        ems
    });
    ems * t.size + t.spacing * shown.chars().count() as f32
}

/// Capitals, letter for letter, so that places in the text stay what they are.
pub fn raised(text: &str) -> String {
    let one = |c: char| {
        let mut up = c.to_uppercase();
        match (up.next(), up.next()) {
            (Some(u), None) => u,
            _ => c,
        }
    };
    text.chars().map(one).collect()
}

/// Ascent, descent and x-height in pixels, whole as browsers have them.
fn rise(t: &Type) -> (f32, f32, f32) {
    let (up, down, x) = on(t, |face| face.cut.rise());
    ((up as f32 * t.size).round(), (down as f32 * t.size).round(), x as f32 * t.size)
}

/// A stretch of a paragraph that is set one way.
#[derive(Clone, Debug)]
pub struct Run {
    /// Bytes of the paragraph's text.
    pub at: Range<usize>,
    pub set: Type,
    pub nowrap: bool,
    /// The text of the slide it is, counted through the whole slide.
    pub from: Option<usize>,
}

/// A box that stands in a line, with its margins.
#[derive(Clone, Copy, Debug)]
pub struct Inset {
    pub at: usize,
    pub w: f32,
    pub h: f32,
    pub base: f32,
    pub valign: VAlign,
}

#[derive(Clone, Debug)]
pub struct Para {
    pub text: String,
    pub runs: Vec<Run>,
    pub boxes: Vec<Inset>,
    pub strut: Type,
    pub align: Align,
    pub breaks: Vec<(usize, bool)>,
    /// The width of the piece before each break, without and with the spaces at its end.
    wide: OnceCell<Vec<(f32, f32)>>,
}

#[derive(Clone, Debug)]
pub struct Bit {
    pub at: Range<usize>,
    pub run: usize,
    pub x: f32,
    pub w: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Line {
    pub at: Range<usize>,
    pub bits: Vec<Bit>,
    /// The corner of each box in the line.
    pub boxes: Vec<(usize, f32, f32)>,
    /// Without the spaces at its end.
    pub width: f32,
    pub top: f32,
    pub height: f32,
    pub base: f32,
}

impl Para {
    pub fn new(text: String, runs: Vec<Run>, boxes: Vec<Inset>, strut: Type, align: Align) -> Self {
        let held = |i: usize| runs.iter().any(|r| r.nowrap && r.at.start < i && i < r.at.end);
        let breaks = linebreaks(&text)
            .map(|(i, how)| (i, how == BreakOpportunity::Mandatory))
            .filter(|(i, hard)| *hard || !held(*i))
            .collect();
        Self { text, runs, boxes, strut, align, breaks, wide: OnceCell::new() }
    }

    /// The pieces of a stretch by run, with their widths.
    fn bits(&self, at: Range<usize>, x: f32) -> Vec<Bit> {
        let mut out = Vec::new();
        let mut x = x;
        for (i, r) in self.runs.iter().enumerate() {
            let part = r.at.start.max(at.start)..r.at.end.min(at.end);
            if part.start < part.end {
                let w = match self.text[part.clone()].starts_with(BOX) {
                    true => self.boxes.iter().find(|b| b.at == part.start).map_or(0.0, |b| b.w),
                    false => self.long(part.clone(), &r.set),
                };
                out.push(Bit { at: part, run: i, x, w });
                x += w;
            }
        }
        out
    }

    /// Word by word, so that a word is shaped once for every place it is in.
    fn long(&self, at: Range<usize>, t: &Type) -> f32 {
        self.text[at]
            .split_inclusive(' ')
            .map(|w| match w.strip_suffix(' ') {
                Some(word) => width(word, t) + width(" ", t),
                None => width(w.trim_end_matches('\n'), t),
            })
            .sum()
    }

    fn sum(&self, at: Range<usize>) -> f32 {
        self.bits(at, 0.0).iter().map(|b| b.w).sum()
    }

    /// Where the spaces at the end of a stretch start.
    fn trimmed(&self, at: Range<usize>) -> usize {
        at.start + self.text[at.clone()].trim_end_matches([' ', '\n']).len()
    }

    /// Measured once: a layout asks for the same words again and again.
    fn pieces(&self) -> impl Iterator<Item = (usize, bool, f32, f32)> {
        let wide = self.wide.get_or_init(|| {
            let mut from = 0;
            let one = |(to, _): &(usize, bool)| {
                let word = self.sum(from..self.trimmed(from..*to));
                let all = self.sum(from..*to);
                from = *to;
                (word, all)
            };
            self.breaks.iter().map(one).collect()
        });
        self.breaks.iter().zip(wide).map(|((to, hard), (word, all))| (*to, *hard, *word, *all))
    }

    /// The narrowest and the widest it can be.
    pub fn reach(&self) -> (f32, f32) {
        let (mut least, mut most, mut line) = (0f32, 0f32, 0f32);
        for (_, hard, word, all) in self.pieces() {
            least = least.max(word);
            most = most.max(line + word);
            line = if hard { 0.0 } else { line + all };
        }
        (least, most)
    }

    pub fn lines(&self, room: f32) -> Vec<Line> {
        let mut out: Vec<Range<usize>> = Vec::new();
        let (mut start, mut from, mut wide) = (0, 0, 0f32);
        // A little more than the room is still in it, or a box as wide as its words would break them.
        let room = room + 0.02;
        for (to, hard, word, all) in self.pieces() {
            if wide + word > room && from > start {
                out.push(start..from);
                (start, wide) = (from, 0.0);
            }
            if word > room {
                // Wider than a whole line: it breaks between letters.
                let end = self.trimmed(from..to);
                for (i, c) in self.text[from..end].char_indices() {
                    let i = from + i;
                    if i > start && self.sum(start..i + c.len_utf8()) > room {
                        out.push(start..i);
                        start = i;
                    }
                }
                wide = self.sum(start..to);
            } else {
                wide += all;
            }
            if hard {
                out.push(start..to);
                (start, wide) = (to, 0.0);
            }
            from = to;
        }
        if out.is_empty() || self.text.ends_with('\n') {
            out.push(self.text.len()..self.text.len());
        }
        let mut top = 0.0;
        out.into_iter()
            .map(|at| {
                let line = self.line(at, room, top);
                top += line.height;
                line
            })
            .collect()
    }

    fn line(&self, at: Range<usize>, room: f32, top: f32) -> Line {
        let end = self.trimmed(at.clone());
        let width: f32 = self.sum(at.start..end);
        let x = match self.align {
            Align::Left => 0.0,
            Align::Center => (room - 0.02 - width) / 2.0,
            Align::Right => room - 0.02 - width,
        };
        let bits = self.bits(at.clone(), x.max(0.0));
        let around = |t: &Type| {
            let (a, d, _) = rise(t);
            let half = (t.line_px() - a - d) / 2.0;
            (a + half, d + half)
        };
        let (mut above, mut below) = around(&self.strut);
        let mut tall = 0f32;
        let inside = |b: &Bit| self.boxes.iter().find(|i| i.at == b.at.start);
        let up = |i: &Inset| match i.valign {
            VAlign::Middle => i.h / 2.0 + rise(&self.strut).2 / 2.0,
            _ => i.base,
        };
        for b in &bits {
            match inside(b) {
                Some(i) if matches!(i.valign, VAlign::Top | VAlign::Bottom) => tall = tall.max(i.h),
                Some(i) => {
                    above = above.max(up(i));
                    below = below.max(i.h - up(i));
                }
                None => {
                    let (a, d) = around(&self.runs[b.run].set);
                    above = above.max(a);
                    below = below.max(d);
                }
            }
        }
        below = below.max(tall - above);
        let place = |b: &Bit| {
            let n = self.boxes.iter().position(|i| i.at == b.at.start)?;
            let i = &self.boxes[n];
            let y = match i.valign {
                VAlign::Top => top,
                VAlign::Bottom => top + above + below - i.h,
                _ => top + above - up(i),
            };
            Some((n, b.x, y))
        };
        let boxes = bits.iter().filter_map(place).collect();
        let base = top + above;
        Line { at, bits, boxes, width, top, height: above + below, base }
    }
}
