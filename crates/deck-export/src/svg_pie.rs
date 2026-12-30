//! Pies and doughnuts, with the words of thin slices beside them.

use std::fmt::Write;

use deck_model::model::Rect;

use crate::places;
use crate::svg_chart::{Drawing, f, share};
use crate::xml::esc;

const PX: f64 = crate::svg::PX;

/// A slice's share as it is written: one that is there is never nothing, and one beside another
/// never the whole.
fn part_of(v: f64) -> String {
    match v {
        v if v > 0.0 && v < 0.005 => "<1%".into(),
        v if (0.995..1.0).contains(&v) => ">99%".into(),
        v => share(v),
    }
}

/// The same as a spreadsheet's format code.
pub(crate) fn part_code(v: f64) -> &'static str {
    match v {
        v if v > 0.0 && v < 0.005 => "\"<1%\"",
        v if (0.995..1.0).contains(&v) => "\">99%\"",
        _ => "0%",
    }
}

/// The words of a slice that go beside a pie.
struct Outside {
    slice: usize,
    left: bool,
    y: f64,
    lines: Vec<String>,
    /// There is room for one line only.
    level: bool,
    /// The middle of the slice.
    from: (f64, f64),
}

/// A pie as it is drawn, in pixels of the slide, when the words of some slices go beside it.
pub(crate) struct Slices {
    pub(crate) middle: (f64, f64),
    pub(crate) radius: f64,
    pub(crate) beside: Vec<Beside>,
}

/// The words of a slice beside a pie.
pub(crate) struct Beside {
    pub(crate) slice: usize,
    /// How far they go from its middle.
    pub(crate) by: (f64, f64),
    /// Its name on the lines it has here and its number, where they are not on one line.
    pub(crate) lines: Option<(Vec<String>, String)>,
}

/// Whether two lines of words, `wide` at most, stay inside a slice of a pie: its hole and its edge, and
/// the angle it begins at and how far it goes.
fn in_slice((hole, radius): (f64, f64), (start, sweep): (f64, f64), wide: f64, size: f64) -> bool {
    let (middle, along) = (start + sweep / 2.0, (hole + radius) / 2.0);
    let (x, y) = (along * middle.cos(), along * middle.sin());
    // A little less than the words, which leave room at the corners.
    let (w, h) = (wide * 0.45, size * 0.95);
    [(-w, -h), (w, -h), (w, h), (-w, h)].iter().all(|(dx, dy)| {
        let (px, py) = (x + dx, y + dy);
        let turn = (py.atan2(px) - middle).rem_euclid(std::f64::consts::TAU);
        let turn = turn.min(std::f64::consts::TAU - turn);
        px.hypot(py) <= radius && px.hypot(py) >= hole && turn <= sweep / 2.0
    })
}

impl Drawing<'_> {
    pub(crate) fn pie(&mut self, r: &Rect, doughnut: bool) {
        let (cx, cy) = ((r.x + r.w / 2.0) * PX, (r.y + r.h / 2.0) * PX);
        let values: Vec<f64> = (0..self.chart.categories.len())
            .map(|c| self.value(0, c).unwrap_or(0.0).max(0.0))
            .collect();
        let total: f64 = values.iter().sum();
        if total <= 0.0 {
            return;
        }
        let words: Vec<(String, String)> = values
            .iter()
            .enumerate()
            .map(|(c, v)| {
                let number = if self.chart.values {
                    self.colors.numbers.label(*v)
                } else {
                    part_of(v / total)
                };
                let name = if self.fit.named { self.chart.categories[c].as_str() } else { "" };
                (name.to_string(), number)
            })
            .collect();
        // The slices whose words have no room in them, which go beside the pie.
        let hollow = if doughnut { 0.55 } else { 0.0 };
        let thin = |radius: f64| -> Vec<bool> {
            let mut angle = -std::f64::consts::FRAC_PI_2;
            let mut out = Vec::new();
            for ((name, number), v) in words.iter().zip(&values) {
                let sweep = v / total * std::f64::consts::TAU;
                let wide = self.width(name).max(self.width(number));
                let ring = (radius * hollow, radius);
                let fits = in_slice(ring, (angle, sweep), wide, self.size);
                out.push(self.chart.spec.labels && *v > 0.0 && !fits);
                angle += sweep;
            }
            out
        };
        let (half_w, half_h) = (r.w * PX / 2.0, r.h * PX / 2.0);
        let mut radius = half_w.min(half_h) * 0.95;
        let mut beside = thin(radius);
        if beside.contains(&true) {
            // A smaller pie makes room for them, and may leave more of them without.
            let small = half_w.min(half_h) * 0.7;
            for _ in 0..3 {
                let widest = (0..values.len())
                    .filter(|c| beside[*c])
                    .map(|c| self.width(format!("{} {}", words[c].0, words[c].1).trim_start()))
                    .fold(0.0, f64::max);
                let room = (half_w - widest - self.size).min(half_h - self.size * 1.6);
                radius = radius.min(room.max(small));
                beside = thin(radius);
            }
        }
        let hole = radius * hollow;
        let mut outside: Vec<Outside> = Vec::new();
        let mut angle = -std::f64::consts::FRAC_PI_2;
        for (c, v) in values.iter().enumerate() {
            if *v <= 0.0 {
                continue;
            }
            let sweep = v / total * std::f64::consts::TAU;
            let color = if self.colors.highlighting() {
                if self.chart.spec.highlight.iter().any(|h| *h == self.chart.categories[c]) {
                    self.theme.accent.clone()
                } else {
                    self.colors.quiet()
                }
            } else {
                self.colors.series(c)
            };
            let at = |a: f64, rr: f64| (cx + rr * a.cos(), cy + rr * a.sin());
            let large = u8::from(sweep > std::f64::consts::PI);
            let (end, sweep) = if sweep >= std::f64::consts::TAU - 1e-9 {
                (angle + std::f64::consts::TAU - 1e-4, std::f64::consts::TAU - 1e-4)
            } else {
                (angle + sweep, sweep)
            };
            let (x1, y1) = at(angle, radius);
            let (x2, y2) = at(end, radius);
            let mut d = format!(
                "M {} {} A {} {} 0 {large} 1 {} {} ",
                f(x1),
                f(y1),
                f(radius),
                f(radius),
                f(x2),
                f(y2)
            );
            if hole > 0.0 {
                let (x3, y3) = at(end, hole);
                let (x4, y4) = at(angle, hole);
                let _ = write!(
                    d,
                    "L {} {} A {} {} 0 {large} 0 {} {} Z",
                    f(x3),
                    f(y3),
                    f(hole),
                    f(hole),
                    f(x4),
                    f(y4)
                );
            } else {
                let _ = write!(d, "L {} {} Z", f(cx), f(cy));
            }
            let _ = write!(
                self.out,
                "<path d=\"{d}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.33\"/>",
                esc(&color),
                esc(&self.theme.background)
            );
            let (name, number) = &words[c];
            if beside[c] {
                let (x, y) = at(angle + sweep / 2.0, radius + self.size * 0.8);
                // On several lines where it is wider than the room at that height.
                let out = (radius * radius - (y - cy).powi(2)).max(0.0).sqrt() + self.size * 0.6;
                outside.push(Outside {
                    slice: c,
                    left: x < cx,
                    y,
                    lines: self.beside_lines(name, number, half_w - out),
                    level: false,
                    from: at(angle + sweep / 2.0, (radius + hole) / 2.0),
                });
            } else if self.chart.spec.labels && !self.fit.named {
                let (lx, ly) = at(angle + sweep / 2.0, (radius + hole) / 2.0);
                let ink = self.ink_on(&color);
                self.label(lx, ly + self.size * 0.35, "middle", &ink, number);
            } else if self.chart.spec.labels {
                let (lx, ly) = at(angle + sweep / 2.0, (radius + hole) / 2.0);
                let ink = self.ink_on(&color);
                self.label(lx, ly - self.size * 0.15, "middle", &ink, name);
                self.label(lx, ly + self.size * 1.05, "middle", &ink, number);
            }
            angle = end;
        }
        let ink = self.theme.muted.clone();
        let mut moved = Vec::new();
        for left in [true, false] {
            let mut side: Vec<&mut Outside> =
                outside.iter_mut().filter(|o| o.left == left).collect();
            side.sort_by(|a, b| a.y.total_cmp(&b.y));
            // One under the other, inside the frame.
            let size = self.size;
            let mut row: Vec<(f64, f64)> =
                side.iter().map(|o| (o.y, size * (o.lines.len() as f64 * 1.15 + 0.1))).collect();
            let edges = (cy - half_h, cy + half_h);
            if !places::spread(&mut row, edges) {
                // On one line each, cut where they have to be.
                for o in side.iter_mut() {
                    let (name, number) = &words[o.slice];
                    let out = (radius * radius - (o.y - cy).powi(2)).max(0.0).sqrt() + size * 0.6;
                    o.lines = vec![self.beside_line(name, number, half_w - out)];
                    o.level = true;
                }
                row = side.iter().map(|o| (o.y, size * 1.25)).collect();
                let whole: f64 = row.iter().map(|r| r.1).sum();
                if whole > edges.1 - edges.0 {
                    row.iter_mut().for_each(|r| r.1 *= (edges.1 - edges.0) / whole * (1.0 - 1e-9));
                    self.lost += 1;
                }
                places::spread(&mut row, edges);
            }
            for (o, (y, _)) in side.into_iter().zip(row) {
                // Beside the pie at that height, where it is the closest to these lines.
                let reach = radius + size * 0.6;
                let near = ((y - cy).abs() - (o.lines.len() as f64 - 1.0) * size * 0.6).max(0.0);
                // At the top of the pie the two sides stay apart.
                let out = (reach * reach - near * near).max(0.0).sqrt().max(size * 0.4);
                let (name, number) = &words[o.slice];
                let whole = format!("{name} {number}").trim_start().to_string();
                // The place may have less room than the one it was measured for.
                let lines = match o.lines.iter().all(|l| self.width(l) <= half_w - out + 0.5) {
                    true => std::mem::take(&mut o.lines),
                    false if o.level || o.lines.len() == 1 => {
                        vec![self.beside_line(name, number, half_w - out)]
                    }
                    false => self.beside_lines(name, number, half_w - out),
                };
                let half = lines.iter().map(|l| self.width(l)).fold(0.0, f64::max) / 2.0;
                let (x, anchor, middle) = if left {
                    (cx - out, "end", cx - out - half)
                } else {
                    (cx + out, "start", cx + out + half)
                };
                for (i, line) in lines.iter().enumerate() {
                    let down = (i as f64 - (lines.len() as f64 - 1.0) / 2.0) * size * 1.15;
                    self.label(x, y + size * 0.35 + down, anchor, &ink, line);
                }
                let said = lines.join(" ");
                // Three letters or fewer do not name a slice.
                if said != whole {
                    self.cuts += 1;
                    if said.chars().count() < number.chars().count() + 6 {
                        self.lost += 1;
                    }
                }
                moved.push(Beside {
                    slice: o.slice,
                    by: (middle - o.from.0, y - o.from.1),
                    lines: (lines.len() > 1 || said != whole).then(|| {
                        let mut names = lines;
                        if let Some(last) = names.last_mut() {
                            *last = last.strip_suffix(&number[..]).unwrap_or(last).into();
                        }
                        (names, number.to_string())
                    }),
                });
            }
        }
        if !moved.is_empty() {
            self.slices = Some(Slices { middle: (cx, cy), radius, beside: moved });
        }
    }

    /// A slice's name, cut where it has to be, and its number on one line.
    fn beside_line(&self, name: &str, number: &str, room: f64) -> String {
        let name = places::cut(name, room - self.width(&format!(" {number}")), |t| self.width(t));
        if name.chars().count() > 1 { format!("{name} {number}") } else { number.to_string() }
    }

    /// A slice's name and number in a room beside the pie: on one line, on up to three, or with the
    /// name cut. The number always ends them.
    fn beside_lines(&self, name: &str, number: &str, room: f64) -> Vec<String> {
        let whole = format!("{name} {number}").trim_start().to_string();
        let (lines, short) = places::wrapped(&whole, room, 3, |t| self.width(t));
        if !short {
            return lines;
        }
        let (mut lines, _) = places::wrapped(name, room, 2, |t| self.width(t));
        lines.retain(|l| l.chars().count() > 1);
        lines.push(number.to_string());
        lines
    }
}
