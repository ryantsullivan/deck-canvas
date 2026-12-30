//! Where a scatter or bubble chart's points go, worked out once for the canvas and for the native
//! chart, so both put each name on the same side of its point.

use deck_model::fit;
use deck_model::layout::ChartScene;
use deck_model::model::{ChartKind, Rect};
use deck_model::numbers::NumberFormat;

use crate::svg::PX;
use crate::svg_chart::steps_between;

/// The radius of a point without a size, in pixels.
pub const POINT: f64 = 5.0;
/// The largest bubble's diameter, as a share of the plot's shorter side: PowerPoint's own.
const LARGEST: f64 = 0.25;

/// The side of its point a name goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Right,
    Left,
    Above,
    Below,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub side: Side,
    /// How far its name is moved from that side, to be clear of others.
    pub by: (f64, f64),
}

/// One axis: its range, its steps and how they are written.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub name: String,
    pub numbers: NumberFormat,
}

/// The plot, in pixels of the page.
pub struct PointPlot {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub across: Scale,
    pub up: Scale,
    /// Each row's point; `None` where a number is missing.
    pub marks: Vec<Option<Mark>>,
}

impl Scale {
    /// An axis over `values`. It starts from zero unless the values sit close together far from
    /// it, by PowerPoint's own rule: when they spread over less than a sixth of the largest.
    fn over(values: &[f64], name: &str, units: Option<&str>, room: f64, ticks: usize) -> Self {
        let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let spread = hi - lo;
        let close = spread > 0.0 && spread < lo.abs().max(hi.abs()) / 6.0 && lo * hi > 0.0;
        let (from, to) = if close { (lo, hi) } else { (lo.min(0.0), hi.max(0.0)) };
        // Bubbles need room to stay inside, though not on the far side of zero.
        let pad = (to - from) * room;
        let from = if from == 0.0 { 0.0 } else { from - pad };
        let to = if to == 0.0 { 0.0 } else { to + pad };
        let (min, max, step) = steps_between(from, to, ticks);
        let years = NumberFormat::years(values.iter().copied());
        let numbers = NumberFormat { plain: years, ..NumberFormat::of_steps(step, units) };
        Scale { min, max, step, name: name.to_string(), numbers }
    }

    /// Where a value lies, from 0 at the start of the axis to 1 at its end.
    fn at(&self, v: f64) -> f64 {
        (v - self.min) / (self.max - self.min)
    }
}

/// Lay the points out in `rect` (inches). `None` when there is nothing to draw or no room.
pub fn plot(chart: &ChartScene, rect: &Rect) -> Option<PointPlot> {
    let column = |i: usize| chart.series.get(i);
    let (xs, ys) = (column(0)?, column(1)?);
    let bubbles = chart.spec.chart == ChartKind::Bubble;
    let sizes = if bubbles { column(2) } else { None };
    let points: Vec<Option<(f64, f64, f64)>> = (0..chart.categories.len())
        .map(|i| {
            let value = |s: &deck_model::layout::Series| s.values.get(i).copied().flatten();
            let size = match sizes {
                Some(s) => value(s).filter(|v| *v > 0.0)?,
                None => 1.0,
            };
            Some((value(xs)?, value(ys)?, size))
        })
        .collect();
    let drawn: Vec<(f64, f64, f64)> = points.iter().copied().flatten().collect();
    if drawn.is_empty() {
        return None;
    }
    let room = if bubbles { LARGEST / 2.0 } else { 0.0 };
    let of = |pick: fn(&(f64, f64, f64)) -> f64| drawn.iter().map(pick).collect::<Vec<_>>();
    let up = Scale::over(&of(|p| p.1), &ys.name, chart.spec.units.as_deref(), room, 5);

    let size = chart.style.size * PX / 72.0;
    let width = |t: &str| fit::width(t, chart.style.set()) * PX;
    let ticks = [up.min, up.max].map(|v| width(&up.numbers.text(v)));
    let x0 = rect.x * PX + ticks[0].max(ticks[1]) + size * 0.8 + size * 1.8;
    // As many steps along the foot as have room for their numbers, the last one inside the chart.
    let right = (rect.x + rect.w) * PX;
    let scale = |ticks: usize| {
        let scale = Scale::over(&of(|p| p.0), &xs.name, None, room, ticks);
        let widest = [scale.min, scale.max].map(|v| width(&scale.numbers.text(v)));
        let x1 = right - (widest[1] / 2.0).max(size);
        let steps = (scale.max - scale.min) / scale.step;
        let fits = widest[0].max(widest[1]) + size * 0.6 <= (x1 - x0) / steps;
        (scale, x1, fits)
    };
    let (across, x1, _) =
        (1..=5).rev().map(scale).find(|(_, _, fits)| *fits).unwrap_or_else(|| scale(1));
    let y0 = rect.y * PX + size * 0.7;
    let y1 = (rect.y + rect.h) * PX - size * 3.4;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let largest = drawn.iter().map(|p| p.2).fold(0.0, f64::max);
    let most = (x1 - x0).min(y1 - y0) * LARGEST / 2.0;
    let mut marks: Vec<Option<Mark>> = points
        .iter()
        .map(|p| {
            p.map(|(x, y, s)| Mark {
                x: x0 + across.at(x) * (x1 - x0),
                y: y1 - up.at(y) * (y1 - y0),
                // A bubble's area stands for its size.
                r: if bubbles { most * (s / largest).sqrt() } else { POINT },
                side: Side::Right,
                by: (0.0, 0.0),
            })
        })
        .collect();
    let names: Vec<f64> = chart.categories.iter().map(|c| width(c)).collect();
    choose_sides(&mut marks, &names, size, (x0, rect.y * PX, right, y1));
    Some(PointPlot { x0, y0, x1, y1, across, up, marks })
}

type Area = (f64, f64, f64, f64);

/// The box of a name on one side of its point.
pub fn name_box(mark: &Mark, side: Side, width: f64, size: f64) -> Area {
    let gap = size * 0.35;
    let (w, h) = (width, size * 1.1);
    let (x, y) = match side {
        Side::Right => (mark.x + mark.r + gap, mark.y - h / 2.0),
        Side::Left => (mark.x - mark.r - gap - w, mark.y - h / 2.0),
        Side::Above => (mark.x - w / 2.0, mark.y - mark.r - gap - h),
        Side::Below => (mark.x - w / 2.0, mark.y + mark.r + gap),
    };
    let (x, y) = (x + mark.by.0, y + mark.by.1);
    (x, y, x + w, y + h)
}

/// Put each name on the first side where it stays in the plot and clear of every point and of the
/// names before it, or else where it covers the least.
fn choose_sides(marks: &mut [Option<Mark>], names: &[f64], size: f64, plot: Area) {
    let shared = |a: &Area, b: &Area| {
        (a.2.min(b.2) - a.0.max(b.0)).max(0.0) * (a.3.min(b.3) - a.1.max(b.1)).max(0.0)
    };
    let dots: Vec<Area> =
        marks.iter().flatten().map(|m| (m.x - m.r, m.y - m.r, m.x + m.r, m.y + m.r)).collect();
    let mut taken: Vec<Option<Area>> = vec![None; marks.len()];
    // Once more, now that the later ones are there too.
    for _ in 0..3 {
        for i in 0..marks.len() {
            let (Some(mark), Some(width)) = (marks[i], names.get(i)) else { continue };
            taken[i] = None;
            let cost = |side: Side, by: (f64, f64)| {
                let area = name_box(&Mark { by, ..mark }, side, *width, size);
                let whole = (area.2 - area.0) * (area.3 - area.1);
                let outside = whole - shared(&area, &plot);
                let others = dots.iter().chain(taken.iter().flatten());
                // Right beside another point, it would seem to be the name of that one.
                let wrong = marks.iter().flatten().filter(|m| {
                    let apart = (m.x - mark.x).hypot(m.y - mark.y);
                    let near = m.r + size * 0.8;
                    apart > size * 1.5
                        && shared(&area, &(m.x - near, m.y - m.r, m.x + near, m.y + m.r)) > 0.0
                });
                outside * 4.0
                    + others.map(|t| shared(&area, t)).sum::<f64>()
                    + wrong.count() as f64 * size * size * 4.0
            };
            let mut best = (Side::Right, (0.0, 0.0), f64::INFINITY);
            // At its side; then some way up or down from there, which costs a little too.
            for step in 0..=6 {
                let by = f64::from(step) * size * 0.6;
                for (side, ways) in [
                    (Side::Right, [-by, by]),
                    (Side::Left, [-by, by]),
                    (Side::Above, [-by, -by]),
                    (Side::Below, [by, by]),
                ] {
                    for way in ways {
                        let cost = cost(side, (0.0, way)) + by * size * 0.5;
                        if cost + 0.5 < best.2 {
                            best = (side, (0.0, way), cost);
                        }
                    }
                }
            }
            let mark = Mark { side: best.0, by: best.1, ..mark };
            taken[i] = Some(name_box(&mark, mark.side, *width, size));
            marks[i] = Some(mark);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(x: f64, y: f64) -> Option<Mark> {
        Some(Mark { x, y, r: 5.0, side: Side::Right, by: (0.0, 0.0) })
    }

    #[test]
    fn a_name_goes_where_it_covers_nothing() {
        // The second point sits where the first one's name would go; the third is at the edge.
        let mut marks = [mark(100.0, 100.0), mark(130.0, 100.0), mark(295.0, 200.0), None];
        choose_sides(&mut marks, &[50.0, 50.0, 50.0, 50.0], 12.0, (0.0, 0.0, 300.0, 300.0));
        let sides: Vec<Side> = marks.iter().flatten().map(|m| m.side).collect();
        assert_eq!(sides, [Side::Left, Side::Right, Side::Left]);
    }

    #[test]
    fn an_axis_leaves_zero_only_for_close_values() {
        let scale = |values: &[f64]| {
            let s = Scale::over(values, "", None, 0.0, 5);
            (s.min, s.max)
        };
        assert_eq!(scale(&[20.0, 80.0]), (0.0, 80.0));
        assert_eq!(scale(&[91.0, 99.0]), (90.0, 100.0));
        assert_eq!(scale(&[-4.0, 8.0]), (-5.0, 10.0));
        assert_eq!(scale(&[5.0]), (0.0, 5.0));
    }
}
