//! The plot of a chart with categories: its scales, its gridlines, and the names below or beside it.

use std::fmt::Write;

use deck_model::model::{ChartKind, Rect};
use deck_model::numbers::NumberFormat;
use deck_model::overlay::Room;

use crate::places;
use crate::svg_chart::{Drawing, axis, f, share, ticks};
use crate::xml::esc;

const PX: f64 = crate::svg::PX;

/// One scale: its ends, and what lies between two gridlines.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Scale {
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) step: f64,
}

/// How the names of the categories stand below the plot.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Names {
    /// Every which one is there.
    pub(crate) every: usize,
    pub(crate) tilted: bool,
}

/// A plot with categories along one side and values along the other, in pixels.
pub(crate) struct Frame {
    pub(crate) horizontal: bool,
    pub(crate) scale: Scale,
    /// The scale of the lines, when it is not the columns'.
    pub(crate) second: Option<Scale>,
    pub(crate) px0: f64,
    pub(crate) py0: f64,
    pub(crate) px1: f64,
    pub(crate) py1: f64,
    /// The width of one category.
    pub(crate) band: f64,
}

/// What a frame has to hold.
pub(crate) struct Holds {
    /// The least and the largest value.
    pub(crate) range: (f64, f64),
    /// The same of lines with a scale of their own.
    pub(crate) second: Option<(f64, f64)>,
    pub(crate) horizontal: bool,
    pub(crate) percent: bool,
    /// Kept beside the plot.
    pub(crate) room: Room,
    /// What the numbers take past the least and the largest value, in pixels.
    pub(crate) past: (f64, f64),
    /// Whether the axis ends on a round number, as marks over the plot need.
    pub(crate) round: bool,
}

impl Frame {
    pub(crate) fn value_at(&self, v: f64) -> f64 {
        let t = (v - self.scale.min) / (self.scale.max - self.scale.min);
        if self.horizontal {
            self.px0 + t * (self.px1 - self.px0)
        } else {
            self.py1 - t * (self.py1 - self.py0)
        }
    }

    /// A value of a line as the columns' scale has it.
    pub(crate) fn as_first(&self, v: f64) -> f64 {
        let Some(own) = self.second else { return v };
        let part = (v - own.min) / (own.max - own.min);
        self.scale.min + part * (self.scale.max - self.scale.min)
    }

    pub(crate) fn band_start(&self, category: usize) -> f64 {
        (if self.horizontal { self.py0 } else { self.px0 }) + self.band * category as f64
    }

    pub(crate) fn plot(&self) -> [f64; 4] {
        [self.px0, self.py0, self.px1, self.py1]
    }
}

/// The scale of the lines whose zero is at the height of the columns' zero, and whose gridlines are
/// the columns' too. Where they are not `read`, its steps can be finer ones.
fn second_scale((lo, hi): (f64, f64), first: Scale, read: bool) -> Scale {
    let (above, below) = (first.max / first.step, -first.min / first.step);
    let need = (hi / above.max(1e-9)).max(if below > 0.0 { -lo / below } else { 0.0 });
    let need = if need > 0.0 { need } else { 1.0 };
    let power = 10f64.powf(need.log10().floor());
    let steps: &[f64] = match read {
        true => &[1.0, 2.0, 2.5, 5.0],
        false => &[1.0, 1.2, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0],
    };
    let steps = steps.iter().map(|m| m * power);
    let step = steps.into_iter().find(|s| *s >= need * (1.0 - 1e-9)).unwrap_or(10.0 * power);
    Scale { min: -below * step + 0.0, max: above * step, step }
}

impl Drawing<'_> {
    /// Whether the values stand beside the plot: when the points don't carry them, or not all.
    fn valued(&self) -> bool {
        !self.chart.spec.labels || self.fit.axis
    }

    /// The axes of a chart with categories: the plot inside them, its gridlines, and the names and
    /// values beside it. `None` when there is no room for a plot.
    pub(crate) fn frame(&mut self, r: &Rect, holds: &Holds) -> Option<Frame> {
        let Holds { horizontal, percent, room, .. } = *holds;
        let (size, valued) = (self.size, self.valued());
        let n_cat = self.chart.categories.len().max(1);
        let (mut px0, mut py0, mut px1, mut py1) =
            (r.x * PX, r.y * PX, (r.x + r.w) * PX, (r.y + r.h) * PX);
        py0 += room.top;
        if valued && !horizontal && self.legend[2] > 0.0 {
            // Half of the topmost value stands above the plot.
            py0 += size * 0.5;
        }
        px1 -= room.right;
        let names = self.chart.categories.clone();

        // The scale, for the plot as it is without the values beside it, which need it to be known.
        let scales = |long: f64| {
            let (mut lo, mut hi) = holds.range;
            if percent {
                let min = ((lo.min(0.0) * 4.0).floor() / 4.0).min(0.0);
                return (Scale { min, max: 1.0, step: 0.25 }, None);
            }
            if holds.second.is_some_and(|s| s.1 > 0.0) {
                // Columns that all go down make room above zero for the lines.
                hi = hi.max(-lo * 0.25);
            }
            if let Some((least, _)) = holds.second.filter(|s| s.0 < 0.0) {
                // The columns make room below zero for the lines.
                let most = holds.second.map_or(0.0, |s| s.1).max(-least * 0.25);
                lo = lo.min(hi.max(-lo * 0.25) * least / most);
            }
            if self.chart.spec.labels && holds.second.is_some() {
                // The lines run above the columns, where the numbers of both have room.
                hi *= 1.35;
            }
            if !(hi - lo).is_normal() {
                (lo, hi) = (lo.min(0.0), hi.max(lo + 1.0));
            }
            let (below, above) = holds.past;
            let share = ((below + above) / long.max(1.0)).min(0.6);
            let per = (hi - lo) / (1.0 - share) / long.max(1.0);
            let shrink =
                if below + above > long * 0.6 { long * 0.6 / (below + above) } else { 1.0 };
            let (from, to) = (lo - below * shrink * per, hi + above * shrink * per);
            // Two values beside the plot never stand on each other.
            let read = if horizontal || !valued {
                5
            } else {
                ((long / (size * 1.7)) as usize).clamp(2, 5)
            };
            // PowerPoint leaves a little more beyond bars that lie down, and there the numbers over
            // their thin parts have to stand clear of each other too.
            let stacked = horizontal && matches!(self.chart.spec.chart, ChartKind::StackedBar);
            let (from, to) = if stacked && self.chart.spec.labels && !holds.round {
                (from * 1.05, to * 1.05)
            } else {
                (from, to)
            };
            // Round ends in any case, as the file may have to say them. Finer where nobody reads them,
            // for the plot to be full.
            let (min, max, step) = axis(
                from,
                to,
                if valued || holds.round {
                    read
                } else if stacked {
                    8
                } else {
                    10
                },
            );
            let first = Scale { min, max, step };
            // The numbers over the lines need the same room as those over the columns.
            let room = if valued { 1.0 } else { to / (to - above * shrink * per).max(1e-9) };
            let second = holds.second.map(|(lo, hi)| second_scale((lo, hi * room), first, valued));
            (first, second)
        };
        let units = self.chart.spec.units.as_deref();
        let own = self.chart.spec.line_units.as_deref();
        let said = |s: Scale, units: Option<&str>| -> Vec<(f64, String)> {
            let steps = NumberFormat::of_steps(s.step, units);
            let text = |v: f64| if percent { share(v) } else { steps.text(v) };
            ticks(s.min, s.max, s.step).map(|v| (v, text(v))).collect()
        };
        // Beside bars that lie down, the names take two fifths of the chart at most.
        let mut beside: Vec<Vec<String>> = Vec::new();
        if horizontal {
            py1 -= if valued { size * 1.8 } else { size * 0.3 };
            let most = (((py1 - py0) / n_cat as f64 / (size * 1.2)) as usize).clamp(1, 3);
            for name in &names {
                let (lines, cut) = places::wrapped(name, r.w * PX * 0.4, most, |t| self.width(t));
                self.cuts += usize::from(cut);
                beside.push(lines);
            }
            let widest = beside.iter().flatten().map(|l| self.width(l)).fold(0.0, f64::max);
            px0 += widest + size;
            if valued {
                // The last value stands with its middle at the edge.
                let (scale, _) = scales(px1 - px0);
                let last = said(scale, units).pop().map_or(0.0, |(_, t)| self.width(&t));
                px1 -= (last / 2.0 - room.right).max(0.0);
            }
        }

        let titled = valued && holds.second.is_some();
        if valued && !horizontal {
            let (first, second) = scales(py1 - py0 - size * 1.8);
            let widest = |all: Vec<(f64, String)>| {
                all.iter().map(|(_, t)| self.width(t)).fold(0.0, f64::max) + size * 0.8
            };
            px0 += widest(said(first, units)) + if titled { size * 1.5 } else { 0.0 };
            if let Some(second) = second {
                px1 -= widest(said(second, own)) + size * 1.5;
            }
        }
        if px1 <= px0 || py1 <= py0 {
            return None;
        }

        // The names below the plot: on several lines, or else every few of them on lines over time,
        // or tilted.
        let mut under: Vec<Vec<String>> = Vec::new();
        let mut stand = Names { every: 1, tilted: false };
        if !horizontal {
            let band = (px1 - px0) / n_cat as f64;
            let (mut turns, mut cuts) = (0.0, 0);
            let wide = |t: &str| self.width(t);
            let flat: Vec<(Vec<String>, bool)> =
                names.iter().map(|n| places::wrapped(n, band * 0.94, 3, wide)).collect();
            let widest = names.iter().map(|n| wide(n)).fold(0.0, f64::max);
            let time = matches!(self.chart.spec.chart, ChartKind::Line | ChartKind::Area);
            let deep = if !flat.iter().any(|f| f.1) {
                under = flat.into_iter().map(|f| f.0).collect();
                size * (0.6 + 1.2 * under.iter().map(Vec::len).max().unwrap_or(1) as f64)
            } else if time && widest <= band * n_cat as f64 / 3.0 {
                stand.every = ((widest + size * 0.6) / band).ceil().max(1.0) as usize;
                under = names.iter().map(|n| vec![n.clone()]).collect();
                turns = 0.1;
                size * 1.8
            } else {
                stand.tilted = true;
                turns = 0.4;
                let most = (py1 - py0) * 0.4 * std::f64::consts::SQRT_2;
                // The first ones reach out to the left of the plot.
                let reach = names.iter().enumerate().map(|(c, n)| {
                    let long = wide(n).min(most) * std::f64::consts::FRAC_1_SQRT_2;
                    long + size * 0.2 - band * (c as f64 + 0.5)
                });
                px0 += reach.fold(0.0, f64::max).min((px1 - px0) * 0.15);
                let band = (px1 - px0) / n_cat as f64;
                for (c, name) in names.iter().enumerate() {
                    // The first ones have the least room to their left.
                    let left =
                        (px0 - r.x * PX + band * (c as f64 + 0.5)) * std::f64::consts::SQRT_2;
                    let name_cut = places::cut(name, most.min(left), wide);
                    cuts += usize::from(name_cut != *name);
                    under.push(vec![name_cut]);
                }
                let widest = under.iter().flatten().map(|n| wide(n)).fold(0.0, f64::max);
                widest * std::f64::consts::FRAC_1_SQRT_2 + size * 1.2
            };
            py1 -= deep;
            self.turns += turns;
            self.cuts += cuts;
        }
        if py1 <= py0 {
            return None;
        }
        self.names = stand;
        let band = (if horizontal { py1 - py0 } else { px1 - px0 }) / n_cat as f64;
        let (scale, second) = scales(if horizontal { px1 - px0 } else { py1 - py0 });
        let frame = Frame { horizontal, scale, second, px0, py0, px1, py1, band };

        // Gridlines and their values. No lines when the points carry their own numbers, which the
        // lines would run through.
        let structure = self.theme.structure.clone();
        let muted = self.theme.muted.clone();
        let grid = " stroke-width=\"0.67\" stroke-opacity=\"0.2\"";
        for (v, text) in said(scale, units).into_iter().filter(|_| valued) {
            let at = frame.value_at(v);
            if horizontal {
                if !self.chart.spec.labels {
                    self.line(at, py0, at, py1, &structure, grid);
                }
                self.text(at, py1 + size * 1.3, "middle", &muted, &text);
            } else {
                if !self.chart.spec.labels {
                    self.line(px0, at, px1, at, &structure, grid);
                }
                self.text(px0 - size * 0.5, at + size * 0.35, "end", &muted, &text);
            }
        }
        if let Some(second) = second.filter(|_| valued) {
            for (v, text) in said(second, own) {
                let at = frame.value_at(frame.as_first(v));
                self.text(px1 + size * 0.5, at + size * 0.35, "start", &muted, &text);
            }
            // Each side says what it counts.
            let lines = self.line_names();
            for (x, name) in [
                (r.x * PX + size, &self.chart.series[0].name.clone()),
                ((r.x + r.w) * PX - room.right, &lines),
            ] {
                let name = places::cut(name, py1 - py0, |t| self.width(t));
                self.upright(x, (py0 + py1) / 2.0, &muted, &name);
            }
        }

        for c in 0..names.len() {
            let mid = frame.band_start(c) + band / 2.0;
            if horizontal {
                let lines = &beside[c];
                let first = mid + size * (0.35 - 0.6 * (lines.len() as f64 - 1.0));
                for (i, line) in lines.iter().enumerate() {
                    let y = first + size * 1.2 * i as f64;
                    self.text(px0 - size * 0.5, y, "end", &muted, line);
                }
            } else if stand.tilted {
                let _ = write!(
                    self.out,
                    "<text transform=\"translate({} {}) rotate(-45)\" text-anchor=\"end\" fill=\"{}\">{}</text>",
                    f(mid + size * 0.3),
                    f(py1 + size * 0.9),
                    esc(&muted),
                    esc(&under[c][0])
                );
            } else if c % stand.every == 0 {
                for (i, line) in under[c].iter().enumerate() {
                    let y = py1 + size * (1.3 + 1.2 * i as f64);
                    self.text(mid, y, "middle", &muted, line);
                }
            }
        }
        Some(frame)
    }

    /// The names of the lines over the columns.
    pub(crate) fn line_names(&self) -> String {
        let names: Vec<&str> = self.chart.series[1..].iter().map(|s| s.name.as_str()).collect();
        names.join(", ")
    }

    /// Words that read from the bottom to the top, with their foot at `x`.
    pub(crate) fn upright(&mut self, x: f64, y: f64, fill: &str, text: &str) {
        let _ = write!(
            self.out,
            "<text transform=\"translate({} {}) rotate(-90)\" text-anchor=\"middle\" fill=\"{}\">{}</text>",
            f(x),
            f(y),
            esc(fill),
            esc(text)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_scales_share_their_zero_and_their_gridlines() {
        let first = Scale { min: -20.0, max: 100.0, step: 20.0 };
        let second = second_scale((-0.1, 0.62), first, true);
        assert_eq!(second, Scale { min: -0.2, max: 1.0, step: 0.2 });
        let free = second_scale((0.0, 0.5), Scale { min: 0.0, max: 100.0, step: 20.0 }, false);
        assert!((free.max - 0.5).abs() < 1e-9 && free.min == 0.0, "{free:?}");
    }
}
