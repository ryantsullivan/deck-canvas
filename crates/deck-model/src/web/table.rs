//! Tables with borders that neighbours share, columns as wide as their words ask for, and merged cells.

use taffy::prelude::*;

use crate::web::css::{Css, Edge, Seen};
use crate::web::flow::{Box2, Flow, Placed, Reader, Rule, drop, seen};

struct Row {
    el: usize,
    /// Whether it is in the head of the table, which stays as low as its words.
    head: bool,
    css: Css,
}

/// A cell as it is read: its styles, its number, its row and column, and how many of each it spans.
type Found<'a> = (Vec<Seen<'a>>, Css, usize, usize, usize, usize, usize);

struct Cell {
    el: usize,
    css: Css,
    row: usize,
    col: usize,
    rows: usize,
    cols: usize,
    flow: Flow,
    /// The narrowest and the widest it can be.
    reach: (f32, f32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Ask {
    Auto,
    Px(f32),
    Share(f32),
}

pub struct Table {
    css: Css,
    rows: Vec<Row>,
    cells: Vec<Cell>,
    asks: Vec<Ask>,
    /// The narrowest and the widest each column can be.
    reach: Vec<(f32, f32)>,
    /// The lines above each row and below the last, then those left of each column and right of the last.
    level: Vec<Vec<Edge>>,
    upright: Vec<Vec<Edge>>,
    widths: Vec<f32>,
    heights: Vec<f32>,
    natural: Vec<f32>,
    done: Option<f32>,
}

fn ask(d: Dimension) -> Ask {
    match d.into_option() {
        Some(px) => Ask::Px(px),
        None if d.is_auto() => Ask::Auto,
        None => Ask::Share(d.value()),
    }
}

impl Table {
    pub fn new(reader: &Reader, path: &[Seen], css: &Css) -> Result<Self, String> {
        let el = path.last().expect("a table").el;
        let mut rows: Vec<Row> = Vec::new();
        let mut found: Vec<Found> = Vec::new();
        let mut asks: Vec<Ask> = Vec::new();
        let mut taken: Vec<Vec<bool>> = Vec::new();
        // Rows stand in the table or in its head and body.
        let mut lines: Vec<(Vec<Seen>, Css, usize, bool)> = Vec::new();
        for (k, s) in el.kids.iter().zip(seen(el)) {
            let Some(s) = s else { continue };
            let own: Vec<Seen> = path.iter().copied().chain([s]).collect();
            let inner = reader.sheet.css(&own, css);
            match s.el.tag.as_str() {
                "tr" => lines.push((own, inner, reader.numbers[&std::ptr::from_ref(k)], false)),
                "col" => asks.push(ask(inner.place.size.width)),
                "colgroup" => {
                    for s in seen(s.el).into_iter().flatten() {
                        let own: Vec<Seen> = own.iter().copied().chain([s]).collect();
                        asks.push(ask(reader.sheet.css(&own, &inner).place.size.width));
                    }
                }
                "thead" | "tbody" => {
                    let head = s.el.tag == "thead";
                    for (k, s) in s.el.kids.iter().zip(seen(s.el)) {
                        let Some(s) = s else { continue };
                        let own: Vec<Seen> = own.iter().copied().chain([s]).collect();
                        let css = reader.sheet.css(&own, &inner);
                        lines.push((own, css, reader.numbers[&std::ptr::from_ref(k)], head));
                    }
                }
                other => return Err(format!("<{other}> cannot stand in a table")),
            }
        }
        for (r, (path, css, number, head)) in lines.into_iter().enumerate() {
            let el = path.last().expect("a row").el;
            let mut c = 0;
            for (k, s) in el.kids.iter().zip(seen(el)) {
                let Some(s) = s else { continue };
                let span = |n: &str| {
                    let n = s.el.attr(n).map_or(Some(1), |v| v.parse::<usize>().ok());
                    n.filter(|n| (1..=100).contains(n)).ok_or("a cell spans 1 to 100")
                };
                let (rs, cs) = (span("rowspan")?, span("colspan")?);
                while taken.get(r).and_then(|t| t.get(c)).copied().unwrap_or(false) {
                    c += 1;
                }
                if taken.len() < r + rs {
                    taken.resize(r + rs, Vec::new());
                }
                for t in &mut taken[r..r + rs] {
                    t.resize(t.len().max(c + cs), false);
                    t[c..c + cs].fill(true);
                }
                let own: Vec<Seen> = path.iter().copied().chain([s]).collect();
                let css = reader.sheet.css(&own, &css);
                found.push((own, css, reader.numbers[&std::ptr::from_ref(k)], r, c, rs, cs));
                c += cs;
            }
            rows.push(Row { el: number, head, css });
        }
        let wide = taken.iter().map(Vec::len).max().unwrap_or(0);
        let high = rows.len();
        asks.resize(wide, Ask::Auto);
        // A line between two cells is the wider of theirs, then of their rows', then of the table's.
        let cell_at = |r: usize, c: usize| {
            found.iter().find(|f| (f.3..f.3 + f.5).contains(&r) && (f.4..f.4 + f.6).contains(&c))
        };
        let best = |all: [Option<&Edge>; 5]| {
            all.into_iter()
                .flatten()
                .fold(Edge::default(), |a, b| if b.width > a.width { b.clone() } else { a })
        };
        let level = (0..=high)
            .map(|r| {
                let one = |c| {
                    let above = r.checked_sub(1).and_then(|r| cell_at(r, c));
                    let below = if r < high { cell_at(r, c) } else { None };
                    if let (Some(a), Some(b)) = (above, below)
                        && a.2 == b.2
                    {
                        return Edge::default();
                    }
                    best([
                        above.map(|f| &f.1.edges[2]),
                        below.map(|f| &f.1.edges[0]),
                        r.checked_sub(1).map(|r| &rows[r].css.edges[2]),
                        rows.get(r).map(|r| &r.css.edges[0]),
                        (r == 0 || r == high).then_some(&css.edges[if r == 0 { 0 } else { 2 }]),
                    ])
                };
                (0..wide).map(one).collect()
            })
            .collect::<Vec<Vec<Edge>>>();
        let upright = (0..high)
            .map(|r| {
                let one = |c: usize| {
                    let left = c.checked_sub(1).and_then(|c| cell_at(r, c));
                    let right = if c < wide { cell_at(r, c) } else { None };
                    if let (Some(a), Some(b)) = (left, right)
                        && a.2 == b.2
                    {
                        return Edge::default();
                    }
                    best([
                        left.map(|f| &f.1.edges[1]),
                        right.map(|f| &f.1.edges[3]),
                        (c == 0).then_some(&rows[r].css.edges[3]),
                        (c == wide).then_some(&rows[r].css.edges[1]),
                        (c == 0 || c == wide).then_some(&css.edges[if c == 0 { 3 } else { 1 }]),
                    ])
                };
                (0..=wide).map(one).collect()
            })
            .collect::<Vec<Vec<Edge>>>();
        let mut cells = Vec::new();
        for (path, mut css, number, row, col, rows, cols) in found {
            let ask = ask(css.place.size.width);
            if cols == 1 && ask != Ask::Auto {
                asks[col] = match (asks[col], ask) {
                    (Ask::Px(a), Ask::Px(b)) => Ask::Px(a.max(b)),
                    (Ask::Auto, b) => b,
                    (a, _) => a,
                };
            }
            // Half of each shared line belongs to the cell.
            let half = |e: &Edge| LengthPercentage::length(e.width / 2.0);
            let last = (row + rows).min(high);
            css.place.border = Rect {
                top: half(&level[row][col]),
                bottom: half(&level[last][col]),
                left: half(&upright[row][col]),
                right: half(&upright[row][(col + cols).min(wide)]),
            };
            let mut flow = reader.flow(&path, css.clone(), number)?;
            flow.widen(Dimension::auto());
            let mut long =
                |w| flow.size(Size { width: w, height: AvailableSpace::MaxContent }).0.width;
            let reach = (long(AvailableSpace::MinContent), long(AvailableSpace::MaxContent));
            let reach = if css.nowrap { (reach.1, reach.1) } else { reach };
            cells.push(Cell { el: number, css, row, col, rows, cols, flow, reach });
        }
        let mut reach = vec![(0f32, 0f32); wide];
        for c in cells.iter().filter(|c| c.cols == 1) {
            let r = &mut reach[c.col];
            *r = (r.0.max(c.reach.0), r.1.max(c.reach.1));
        }
        for (r, a) in reach.iter_mut().zip(&asks) {
            if let Ask::Px(px) = a {
                r.1 = px.max(r.0);
            }
        }
        for c in cells.iter().filter(|c| c.cols > 1) {
            let some = &mut reach[c.col..c.col + c.cols];
            let (least, most) = some.iter().fold((0.0, 0.0), |s, r| (s.0 + r.0, s.1 + r.1));
            let share = |r: f32| if most > 0.0 { r / most } else { 1.0 / c.cols as f32 };
            for r in some {
                let part = share(r.1);
                r.0 += (c.reach.0 - least).max(0.0) * part;
                r.1 = r.0.max(r.1 + (c.reach.1 - most).max(0.0) * part);
            }
        }
        Ok(Self {
            css: css.clone(),
            rows,
            cells,
            asks,
            reach,
            level,
            upright,
            widths: Vec::new(),
            heights: Vec::new(),
            natural: Vec::new(),
            done: None,
        })
    }

    /// Half of the widest line on each side of the table, which stands outside its cells.
    fn around(&self) -> [f32; 4] {
        let most =
            |e: &mut dyn Iterator<Item = &Edge>| e.map(|e| e.width).fold(0.0, f32::max) / 2.0;
        [
            most(&mut self.level.first().into_iter().flatten()),
            most(&mut self.upright.iter().filter_map(|r| r.last())),
            most(&mut self.level.last().into_iter().flatten()),
            most(&mut self.upright.iter().filter_map(|r| r.first())),
        ]
    }

    pub fn size(&mut self, known: Option<f32>, space: AvailableSpace) -> (f32, f32) {
        let [top, right, bottom, left] = self.around();
        let sum = |f: fn(&(f32, f32)) -> f32| self.reach.iter().map(f).sum::<f32>() + left + right;
        let (least, most) = (sum(|r| r.0), sum(|r| r.1));
        let w = known.unwrap_or(match space {
            AvailableSpace::Definite(w) => most.min(w).max(least),
            AvailableSpace::MinContent => least,
            AvailableSpace::MaxContent => most,
        });
        self.arrange(w, None);
        (w.max(least), self.natural.iter().sum::<f32>() + top + bottom)
    }

    /// The width of each column in a table so wide, as browsers share it out.
    fn columns(&self, room: f32) -> Vec<f32> {
        let n = self.reach.len();
        if self.css.fixed_table {
            let fixed = |a: &Ask| match a {
                Ask::Px(px) => *px,
                Ask::Share(s) => s * room,
                Ask::Auto => 0.0,
            };
            let taken: f32 = self.asks.iter().map(fixed).sum();
            let open = self.asks.iter().filter(|a| **a == Ask::Auto).count();
            let spare = (room - taken).max(0.0);
            return match open {
                0 => self.asks.iter().map(|a| fixed(a) * room / taken.max(1.0)).collect(),
                _ => {
                    let each = spare / open as f32;
                    let one = |a: &Ask| if *a == Ask::Auto { each } else { fixed(a) };
                    self.asks.iter().map(one).collect()
                }
            };
        }
        // Four ways to set them, each wider than the last; the room falls between two of them.
        let way = |step: usize| -> Vec<f32> {
            self.asks
                .iter()
                .zip(&self.reach)
                .map(|(a, (least, most))| match a {
                    Ask::Share(s) if step >= 1 => (s * room).max(*least),
                    Ask::Px(_) if step >= 2 => *most,
                    Ask::Auto if step >= 3 => *most,
                    _ => *least,
                })
                .collect()
        };
        let mut before = way(0);
        let total = |w: &[f32]| w.iter().sum::<f32>();
        if total(&before) >= room {
            return before;
        }
        for step in 1..=3 {
            let next = way(step);
            let (a, b) = (total(&before), total(&next));
            if b >= room {
                let part = if b > a { (room - a) / (b - a) } else { 0.0 };
                return before.iter().zip(&next).map(|(a, b)| a + (b - a) * part).collect();
            }
            before = next;
        }
        // Room to spare goes to the columns that asked for nothing, by how wide their words are.
        let spare = room - total(&before);
        let takes = |kind: fn(&Ask) -> bool| -> Option<Vec<f32>> {
            let part = |i: usize| if kind(&self.asks[i]) { self.reach[i].1 } else { 0.0 };
            let sum: f32 = (0..n).map(part).sum();
            (sum > 0.0).then(|| (0..n).map(|i| before[i] + spare * part(i) / sum).collect())
        };
        takes(|a| *a == Ask::Auto)
            .or_else(|| takes(|a| matches!(a, Ask::Px(_))))
            .or_else(|| takes(|_| true))
            .unwrap_or_else(|| before.iter().map(|w| w + spare / n.max(1) as f32).collect())
    }

    pub fn arrange(&mut self, width: f32, height: Option<f32>) {
        let [top, right, bottom, left] = self.around();
        if self.done != Some(width) {
            self.widths = self.columns(width - left - right);
            let mut rows: Vec<f32> = self
                .rows
                .iter()
                .map(|r| r.css.place.size.height.into_option().unwrap_or(0.0))
                .collect();
            let high = rows.len();
            let mut merged = Vec::new();
            for c in &mut self.cells {
                let w: f32 = self.widths[c.col..c.col + c.cols].iter().sum();
                c.flow.widen(Dimension::length(w));
                let own =
                    c.flow.size(Size { width: length(w), height: AvailableSpace::MaxContent });
                let h = own.0.height.max(c.css.place.size.height.into_option().unwrap_or(0.0));
                match c.rows {
                    1 => rows[c.row] = rows[c.row].max(h),
                    n => merged.push((c.row, (c.row + n).min(high), h)),
                }
            }
            for (from, to, h) in merged {
                let has: f32 = rows[from..to].iter().sum();
                if h > has {
                    let each = (h - has) / (to - from) as f32;
                    rows[from..to].iter_mut().for_each(|r| *r += each);
                }
            }
            self.natural = rows;
            self.done = Some(width);
        }
        self.heights = self.natural.clone();
        if let Some(h) = height {
            let spare = h - top - bottom - self.natural.iter().sum::<f32>();
            let all = self.rows.iter().all(|r| r.head);
            let grows = |r: &Row| all || !r.head;
            let has = |(r, h): (&Row, &f32)| if grows(r) { *h } else { 0.0 };
            let has: f32 = self.rows.iter().zip(&self.natural).map(has).sum();
            if spare > 0.01 && has > 0.0 {
                for (r, h) in self.rows.iter().zip(&mut self.heights).filter(|(r, _)| grows(r)) {
                    let _ = r;
                    *h += spare * *h / has;
                }
            }
        }
    }

    fn stops(&self, x: f32, y: f32) -> (Vec<f32>, Vec<f32>) {
        let [top, _, _, left] = self.around();
        let run = |start: f32, all: &[f32]| {
            let mut at = start;
            let mut out = vec![at];
            out.extend(all.iter().map(|w| {
                at += w;
                at
            }));
            out
        };
        (run(x + left, &self.widths), run(y + top, &self.heights))
    }

    pub fn place(&mut self, x: f32, y: f32, out: &mut Vec<Placed>) {
        let (xs, ys) = self.stops(x, y);
        let span = |a: f32, b: f32, c: f32, d: f32| Box2 { x: a, y: c, w: b - a, h: d - c };
        for (r, row) in self.rows.iter().enumerate() {
            let at = span(xs[0], xs[xs.len() - 1], ys[r], ys[r + 1]);
            let mut css = row.css.clone();
            css.edges = Default::default();
            out.push(Placed {
                el: Some(row.el),
                within: row.el,
                at,
                css,
                words: None,
                rules: vec![],
                inline: false,
            });
        }
        for c in &mut self.cells {
            let down = ys[(c.row + c.rows).min(ys.len() - 1)];
            let at = span(xs[c.col], xs[c.col + c.cols], ys[c.row], down);
            let own = c.flow.size(Size { width: length(at.w), height: AvailableSpace::MaxContent });
            let lower = drop(c.css.valign, at.h - own.0.height);
            let from = out.len();
            c.flow.place(at.x, at.y + lower, false, out);
            // The cell is as high as its row; its words stand where they are asked to.
            let cell = &mut out[from];
            debug_assert_eq!(cell.el, Some(c.el));
            if let Some(w) = &mut cell.words {
                w.top += lower;
            }
            cell.at = at;
            cell.css.edges = Default::default();
        }
    }

    /// Where its columns and rows begin, and the last ones end.
    pub fn lines(&self, x: f32, y: f32) -> (Vec<f32>, Vec<f32>) {
        self.stops(x, y)
    }

    /// The lines of the table, each as long as it runs the same.
    pub fn rules(&self, x: f32, y: f32) -> Vec<Rule> {
        let (xs, ys) = self.stops(x, y);
        let mut out: Vec<Rule> = Vec::new();
        for (r, line) in self.level.iter().enumerate() {
            let from = out.len();
            for (c, edge) in line.iter().enumerate().filter(|(_, e)| e.width > 0.0) {
                match out[from..].last_mut() {
                    Some(l) if l.to.0 == xs[c] && l.edge == *edge => l.to.0 = xs[c + 1],
                    _ => out.push(Rule {
                        from: (xs[c], ys[r]),
                        to: (xs[c + 1], ys[r]),
                        edge: edge.clone(),
                    }),
                }
            }
        }
        for c in 0..xs.len() {
            let from = out.len();
            for (r, edge) in self.upright.iter().map(|l| &l[c]).enumerate() {
                if edge.width == 0.0 {
                    continue;
                }
                match out[from..].last_mut() {
                    Some(l) if l.to.1 == ys[r] && l.edge == *edge => l.to.1 = ys[r + 1],
                    _ => out.push(Rule {
                        from: (xs[c], ys[r]),
                        to: (xs[c], ys[r + 1]),
                        edge: edge.clone(),
                    }),
                }
            }
        }
        out
    }
}
