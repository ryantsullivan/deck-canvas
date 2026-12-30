//! Bars, lines and areas on a category axis, waterfalls and funnels, with their numbers.

use std::fmt::Write;

use deck_model::model::{ChartKind, Rect};
use deck_model::overlay::{Arrow, Room};

use crate::chart::FUNNEL_GAP;
use crate::derived::{self, Step};
use crate::overlays::{self, Mark, Overlay};
use crate::places::{self, Places, Spot};
use crate::svg_axes::{Frame, Holds};
use crate::svg_chart::{Drawing, f, painted};
use crate::xml::esc;

const PX: f64 = crate::svg::PX;

/// From the point of a line to the middle of its number, in sizes of the number.
const OFF_LINE: f64 = 1.05;
/// From the end of a column to the middle of its number.
const OFF_BAR: f64 = 0.85;

/// What a number may lie on.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Ground {
    /// Its own bar, or nothing.
    Clear,
    /// Bars that are not its own, on a plate.
    Bars,
    /// Areas of any color, always on a plate.
    Areas,
}

/// One part of a stacked bar: where it begins and ends along the values, and its number.
struct Part {
    series: usize,
    from: f64,
    to: f64,
    ink: String,
    text: String,
}

impl Drawing<'_> {
    /// How much a number takes, wide and tall. Digits stand on their line, so they are not as tall as
    /// their size.
    fn number_size(&self, text: &str) -> (f64, f64) {
        let (w, h) = (self.width(text), self.size * 0.8);
        if self.fit.turned { (h, w) } else { (w, h) }
    }

    /// Put a number on the best of its `spots`, or leave it out where none has room. `from` is where
    /// the file would have it.
    pub(crate) fn number(
        &mut self,
        places: &mut Places,
        (series, category): (usize, usize),
        text: &str,
        from: (f64, f64),
        spots: &[Spot],
        ground: Ground,
    ) {
        let size = self.number_size(text);
        let chosen = places.choose(spots, size, ground != Ground::Clear);
        let own = match ground {
            Ground::Clear => self.theme.muted.clone(),
            Ground::Bars | Ground::Areas => self.colors.number_ink(series),
        };
        let Some((i, plate)) = chosen else {
            self.lost += 1;
            let put =
                Put { series, category, by: (0.0, 0.0), ink: own, plate: false, shown: false };
            self.puts.push(put);
            return;
        };
        let (x, y) = spots[i].at;
        // Upright in its own column, it needs the ink of that column more than a plate over it.
        let plate =
            (plate || ground == Ground::Areas) && !(self.fit.turned && spots[i].ink.is_some());
        let ink = spots[i].ink.clone().filter(|_| !plate).unwrap_or(own);
        self.write_number((x, y), &ink, plate, text);
        let by = (x - from.0, y - from.1);
        self.puts.push(Put { series, category, by, ink, plate, shown: true });
    }

    fn write_number(&mut self, (x, y): (f64, f64), ink: &str, plate: bool, text: &str) {
        if self.fit.turned {
            let at = self.out.len();
            if plate {
                let (w, h) = (self.size * 1.15, self.width(text) + self.size * 0.4);
                let ground = self.theme.background.clone();
                self.rect(x - w / 2.0, y - h / 2.0, w, h, &ground);
            }
            self.upright(x + self.size * 0.35, y, ink, text);
            let written = self.out.split_off(at);
            self.later.push_str(&written);
        } else if plate {
            self.plated(x, y + self.size * 0.35, ink, text);
        } else {
            self.label(x, y + self.size * 0.35, "middle", ink, text);
        }
    }

    /// The numbers of a stack at one category: in their part, or beside the bar where that is too
    /// thin for them.
    fn stack_numbers(
        &mut self,
        places: &mut Places,
        category: usize,
        parts: &[Part],
        (offset, bar, gap): (f64, f64, f64),
        horizontal: bool,
    ) {
        let size = self.size;
        let across = offset + bar / 2.0;
        let mut thin: Vec<(&Part, f64)> = Vec::new();
        for part in parts {
            let (middle, long) = ((part.from + part.to) / 2.0, (part.to - part.from).abs());
            let wide = self.width(&part.text);
            // Whether its part is long enough for it, and the bar wide enough.
            let (part_fits, bar_fits) = if horizontal {
                (long >= wide + size * 0.3, bar >= size)
            } else {
                (long >= size, bar >= wide + size * 0.1 && !self.fit.aside)
            };
            if part_fits && !horizontal {
                self.stacked[usize::from(bar_fits)] += 1;
                if bar_fits && bar < wide + size * 0.3 {
                    // It nearly touches the sides of its column.
                    self.turns += 0.005;
                }
            }
            if !(part_fits && bar_fits) {
                if horizontal && part_fits {
                    // Smaller, it would stand in its part, where nobody has to look for it.
                    self.turns += 0.01;
                }
                thin.push((part, middle));
                continue;
            }
            let at = |along: f64| if horizontal { (along, across) } else { (across, along) };
            // Off a line that runs through its middle, inside its part.
            let room = (long - if horizontal { wide } else { size }).max(0.0) / 2.0;
            let step = if horizontal { wide / 2.0 + size * 0.4 } else { size * 0.9 };
            let mut spots = vec![Spot::on(at(middle).0, at(middle).1, part.ink.clone())];
            for by in
                [-step, step, -step * 1.5, step * 1.5].into_iter().filter(|by| by.abs() <= room)
            {
                spots.push(Spot::on(at(middle + by).0, at(middle + by).1, part.ink.clone()));
            }
            let who = (part.series, category);
            self.number(places, who, &part.text, at(middle), &spots, Ground::Clear);
        }
        // Those beside it stand clear of each other, in the order of their parts.
        thin.sort_by(|a, b| a.1.total_cmp(&b.1));
        let long = |p: &Part| match horizontal {
            true => self.width(&p.text) + size * 0.6,
            false => size * 1.1,
        };
        let edges = match horizontal {
            true => (places.inside[0], places.inside[2]),
            false => (places.inside[1], places.inside[3]),
        };
        let mut row: Vec<(f64, f64)> = thin.iter().map(|(p, at)| (*at, long(p))).collect();
        // The thinnest go first where there is no room for all.
        let mut kept: Vec<usize> = (0..row.len()).collect();
        while !places::spread(&mut row, edges) || row_strays(&row, &kept, &thin, size * 3.5) {
            let length = |i: &usize| (thin[*i].0.to - thin[*i].0.from).abs();
            let Some(least) =
                (0..kept.len()).min_by(|a, b| length(&kept[*a]).total_cmp(&length(&kept[*b])))
            else {
                break;
            };
            kept.remove(least);
            row = kept.iter().map(|i| (thin[*i].1, long(thin[*i].0))).collect();
        }
        for (i, (part, middle)) in thin.iter().enumerate() {
            let mut spots = Vec::new();
            let missed = self.lost;
            if let Some(at) = kept.iter().position(|k| *k == i).map(|k| row[k].0) {
                let (w, h) = (self.width(&part.text), size * 0.8);
                if horizontal && gap < size * 1.3 {
                    // Halfway between two bars nobody could tell whose it is.
                } else if horizontal {
                    // Always above its bar, or nobody could tell which of two rows it belongs to.
                    spots.push(Spot::beside(at, offset - size * 0.15 - h / 2.0));
                } else if category + 1 == self.chart.categories.len() || w + size * 0.5 <= gap {
                    // Always to its right, and never over the next bar, whose number it would seem.
                    spots.push(Spot::beside(offset + bar + size * 0.25 + w / 2.0, at));
                }
            }
            let from = if horizontal { (*middle, across) } else { (across, *middle) };
            self.number(places, (part.series, category), &part.text, from, &spots, Ground::Clear);
            if self.lost > missed && !horizontal && (part.to - part.from).abs() >= size {
                // A large part is missed more than a thin one.
                self.turns += 0.5;
            }
        }
    }

    /// What the numbers at the side of the last stack need to the right of the plot.
    fn room_at_last(&self, frame: &Frame, parts: &[f64]) -> f64 {
        let (size, c) = (self.size, self.chart.categories.len() - 1);
        let bar = frame.band / (1.0 + self.fit.gap);
        let widest = (0..parts.len())
            .filter_map(|s| Some((s, self.value(s, c)?)))
            .map(|(s, v)| (self.width(&self.numbers[s].label(v)), parts[s]))
            .filter(|(wide, long)| *long < size || bar < wide + size * 0.1 || self.fit.aside)
            .map(|(wide, _)| wide)
            .fold(0.0, f64::max);
        let need = if widest > 0.0 { widest + size * 0.35 } else { 0.0 };
        // The plot gets narrower for it, and with it the gap that is there already.
        (need - bar * self.fit.gap / 2.0 * 0.85).max(0.0)
    }

    /// What the numbers take past the least and the largest value.
    fn past(&self, horizontal: bool, series: &[usize]) -> (f64, f64) {
        let size = self.size;
        let widest = |keep: fn(f64) -> bool| {
            let all = series.iter().flat_map(|s| {
                let numbers = &self.numbers[*s];
                let kept = self.chart.series[*s].values.iter().flatten().copied();
                kept.filter(move |v| v.is_finite() && keep(*v)).map(move |v| numbers.label(v))
            });
            all.map(|t| self.width(&t)).fold(0.0, f64::max)
        };
        if horizontal || self.fit.turned {
            let most = |w: f64| if w > 0.0 { w + size * 0.6 } else { 0.0 };
            return (most(widest(|v| v < 0.0)), most(widest(|v| v >= 0.0)));
        }
        let below = widest(|v| v < 0.0) > 0.0;
        (if below { size * 1.5 } else { 0.0 }, size * 1.5)
    }

    /// Bars that each start where the one before ended.
    pub(crate) fn waterfall(&mut self, r: &Rect) {
        let steps = derived::steps(self.chart);
        let ends = |f: fn(&Step) -> f64| steps.iter().flatten().map(f).collect::<Vec<_>>();
        let lo = ends(Step::low).into_iter().fold(0.0, f64::min);
        let hi = ends(Step::high).into_iter().fold(0.0, f64::max);
        let (labels, size) = (self.chart.spec.labels, self.size);
        let past = match labels {
            true => (if lo < 0.0 { size * 1.5 } else { 0.0 }, size * 1.5),
            false => (0.0, 0.0),
        };
        let holds = Holds {
            range: (lo, hi),
            second: None,
            horizontal: false,
            percent: false,
            room: Room::default(),
            past,
            round: false,
        };
        let Some(frame) = self.frame(r, &holds) else { return };
        self.scale = (frame.scale, None);
        self.plot = frame.plot();
        let bar = frame.band / 1.6;
        let mut places = self.places(r, &frame);
        let at = frame.value_at(0.0);
        match frame.horizontal {
            true => places.zero((at, frame.py0), (at, frame.py1)),
            false => places.zero((frame.px0, at), (frame.px1, at)),
        }
        let left = |c: usize| frame.band_start(c) + bar * 0.3;
        for (c, step) in steps.iter().enumerate() {
            let Some(step) = step else { continue };
            let (top, bottom) = (frame.value_at(step.high()), frame.value_at(step.low()));
            let color = self.colors.step(step.kind, c);
            self.rect(left(c), top, bar, bottom - top, &color);
            places.bar([left(c), top, left(c) + bar, bottom]);
        }
        for (c, step) in steps.iter().enumerate().filter(|_| labels) {
            let Some(step) = step else { continue };
            let text = derived::step_text(&self.colors.numbers, step);
            let (top, bottom) = (frame.value_at(step.high()), frame.value_at(step.low()));
            let mid = left(c) + bar / 2.0;
            // The file has a bar through zero in two parts, and the number on the longer one.
            let zero = frame.value_at(0.0);
            let (from, to) = match step.crosses() {
                true if zero - top >= bottom - zero => (top, zero),
                true => (zero, bottom),
                false => (top, bottom),
            };
            let middle = (from + to) / 2.0;
            let mut spots = Vec::new();
            if to - from >= size * 1.1 && self.width(&text) + size * 0.3 <= bar {
                let ink = self.ink_on(&self.colors.step(step.kind, c));
                spots.push(Spot::on(mid, middle, ink));
            }
            spots.push(Spot::beside(mid, top - size * OFF_BAR));
            spots.push(Spot::beside(mid, bottom + size * OFF_BAR));
            self.number(&mut places, (0, c), &text, (mid, middle), &spots, Ground::Clear);
        }
        let (zero, structure) = (frame.value_at(0.0), self.theme.structure.clone());
        self.line(frame.px0, zero, frame.px1, zero, &structure, " stroke-width=\"1\"");
    }

    /// Centred bars from top to bottom, one per stage.
    pub(crate) fn funnel(&mut self, r: &Rect) {
        let (stages, longest) = derived::stages(self.chart);
        let size = self.size;
        let band = r.h * PX / stages.len().max(1) as f64;
        let most = ((band / (size * 1.2)) as usize).clamp(1, 3);
        let mut names = Vec::new();
        for name in &self.chart.categories {
            let (lines, cut) = places::wrapped(name, r.w * PX * 0.4, most, |t| self.width(t));
            self.cuts += usize::from(cut);
            names.push(lines);
        }
        let widest = names.iter().flatten().map(|l| self.width(l)).fold(0.0, f64::max);
        let (x0, x1) = (r.x * PX + widest + size, (r.x + r.w) * PX);
        if x1 <= x0 || longest <= 0.0 {
            return;
        }
        self.plot = [x0, r.y * PX, x1, (r.y + r.h) * PX];
        let mut places = Places::within(self.plot);
        let bar = band / (1.0 + FUNNEL_GAP);
        let (middle, muted) = ((x0 + x1) / 2.0, self.theme.muted.clone());
        for (c, value) in stages.iter().enumerate() {
            let y = r.y * PX + band * c as f64 + (band - bar) / 2.0;
            let base = y + bar / 2.0 + size * 0.35;
            for (i, line) in names[c].iter().enumerate() {
                let down = i as f64 - (names[c].len() as f64 - 1.0) / 2.0;
                self.text(x0 - size * 0.5, base + size * 1.2 * down, "end", &muted, line);
            }
            let Some(value) = value else { continue };
            let w = (x1 - x0) * value / longest;
            let color = self.point_color(0, c);
            self.rect(middle - w / 2.0, y, w, bar, &color);
            if self.chart.spec.labels {
                let text = self.colors.numbers.label(self.value(0, c).unwrap_or(*value));
                let (wide, at) = (self.width(&text), y + bar / 2.0);
                let aside = w / 2.0 + size * 0.5 + wide / 2.0;
                let spots = if wide + size <= w {
                    vec![Spot::on(middle, at, self.ink_on(&color))]
                } else {
                    vec![Spot::beside(middle + aside, at), Spot::beside(middle - aside, at)]
                };
                self.number(&mut places, (0, c), &text, (middle, at), &spots, Ground::Clear);
            }
        }
    }

    /// Nothing on the plot yet. Words may go past its sides, but not over the names below it.
    fn places(&self, r: &Rect, frame: &Frame) -> Places {
        let inside = if frame.horizontal {
            [frame.px0, frame.py0, (r.x + r.w) * PX, (r.y + r.h) * PX]
        } else {
            let right = if frame.second.is_some() { frame.px1 } else { (r.x + r.w) * PX };
            let left = if self.fit.axis { frame.px0 } else { r.x * PX };
            [left, r.y * PX, right, frame.py1]
        };
        Places::within(inside)
    }

    /// The frame again, with room for the numbers beside the last stack where they need it.
    fn beside_last(
        &mut self,
        r: &Rect,
        frame: Frame,
        holds: &mut Holds,
        start: (usize, f64, usize),
    ) -> Frame {
        let last = self.chart.categories.len() - 1;
        let values: Vec<f64> =
            (0..self.chart.series.len()).map(|s| self.value(s, last).unwrap_or(0.0)).collect();
        let total: f64 = values.iter().map(|v| v.abs()).sum();
        let whole = if holds.percent && total > 0.0 { total } else { 1.0 };
        let long = |v: &f64| (frame.value_at(v / whole) - frame.value_at(0.0)).abs();
        let parts: Vec<f64> = values.iter().map(long).collect();
        let right = self.room_at_last(&frame, &parts);
        if right <= 0.0 || right > r.w * PX * 0.2 {
            return frame;
        }
        let before = self.out.split_off(start.0);
        let was = (self.turns, self.cuts, self.names);
        holds.room.right = right;
        (self.turns, self.cuts) = (start.1, start.2);
        match self.frame(r, holds) {
            Some(narrower) => narrower,
            None => {
                self.out.truncate(start.0);
                self.out.push_str(&before);
                (self.turns, self.cuts, self.names) = was;
                frame
            }
        }
    }

    /// The least and the largest value of some series, with zero between them.
    fn range(&self, series: &[usize]) -> (f64, f64) {
        let all = series
            .iter()
            .flat_map(|s| (0..self.chart.categories.len()).filter_map(move |c| self.value(*s, c)));
        all.fold((0.0, 0.0), |(lo, hi), v| (lo.min(v), hi.max(v)))
    }

    /// Bars, lines and areas on a category axis.
    pub(crate) fn cartesian(&mut self, r: &Rect, kind: ChartKind) {
        use ChartKind::*;
        let horizontal = matches!(kind, Bar | StackedBar | PercentBar);
        let stacked = matches!(kind, StackedColumn | StackedBar | PercentColumn | PercentBar);
        let percent = matches!(kind, PercentColumn | PercentBar);
        let n_cat = self.chart.categories.len();
        let n_ser = self.chart.series.len();
        let all: Vec<usize> = (0..n_ser).collect();
        let (bar_series, line_series): (Vec<usize>, Vec<usize>) = match kind {
            Line => (vec![], all.clone()),
            Area => (vec![], vec![]),
            Combo => (vec![0], (1..n_ser).collect()),
            _ => (all.clone(), vec![]),
        };
        let area = kind == Area;
        let (labels, size) = (self.chart.spec.labels, self.size);

        // The value range.
        let own_scale = self.chart.second_scale();
        let (mut lo, mut hi) = if own_scale { self.range(&[0]) } else { self.range(&all) };
        if stacked {
            (lo, hi) = (0.0, 0.0);
            for c in 0..n_cat {
                let (mut pos, mut neg) = (0.0, 0.0);
                let total: f64 = (0..n_ser).filter_map(|s| self.value(s, c)).map(f64::abs).sum();
                for s in 0..n_ser {
                    let mut v = self.value(s, c).unwrap_or(0.0);
                    if percent && total > 0.0 {
                        v /= total;
                    }
                    if v >= 0.0 { pos += v } else { neg += v }
                }
                hi = hi.max(pos);
                lo = lo.min(neg);
            }
        }
        let plan = self.plan.take();
        if let Some(plan) = &plan {
            // A target beyond every bar stays on the axis.
            hi = plan.lines.iter().map(|l| l.at).fold(hi, f64::max);
            lo = plan.lines.iter().map(|l| l.at).fold(lo, f64::min);
        }
        let mut past = match labels && !stacked {
            true => self.past(horizontal, &all),
            false => (0.0, 0.0),
        };
        let mut room = plan.as_ref().map(|p| p.room).unwrap_or_default();
        // Upright numbers stand in their columns where they would take the columns' own height.
        let within = self.fit.turned && past.1 > (r.h * PX - room.top - size * 1.8).max(0.0) * 0.5;
        if within {
            past = (0.0, 0.0);
            self.turns += 0.05;
        }
        if plan.is_some() && labels {
            // The plan counts on the numbers being past the plot.
            if horizontal {
                room.right = room.right.max(past.1);
            } else {
                room.top += if self.fit.turned && !within { past.1 } else { size * 1.4 };
            }
            past.1 = 0.0;
        } else if self.fit.turned {
            // Upright numbers need more than a scale has to spare. Over the plot they have it whatever
            // scale the file ends up with.
            room.top += past.1;
            past.1 = 0.0;
        } else if labels && stacked && !horizontal {
            past.1 = size * 0.4;
        }
        let mut holds = Holds {
            range: (lo, hi),
            second: own_scale.then(|| self.range(&line_series)),
            horizontal,
            percent,
            room,
            past,
            round: plan.is_some(),
        };
        let start = (self.out.len(), self.turns, self.cuts);
        let (frame, plan) = match self.frame(r, &holds) {
            Some(frame) => (frame, plan),
            // The bars come first when the frame has no room for both.
            None => {
                self.out.truncate(start.0);
                (self.turns, self.cuts) = (start.1, start.2);
                holds.room = Room::default();
                match self.frame(r, &holds) {
                    Some(frame) => (frame, None),
                    None => return,
                }
            }
        };
        let frame = match labels && stacked && !horizontal && plan.is_none() && self.fit.last {
            true => self.beside_last(r, frame, &mut holds, start),
            false => frame,
        };
        let Frame { px0, py0, px1, py1, band, .. } = frame;
        self.plot = frame.plot();
        self.scale = (frame.scale, frame.second);
        let structure = self.theme.structure.clone();
        let value_at = |v: f64| frame.value_at(v);
        let point_at = |s: usize, v: f64| {
            value_at(if line_series.contains(&s) { frame.as_first(v) } else { v })
        };
        let band_start = |c: usize| frame.band_start(c);
        let zero = value_at(0.0);
        // A cluster per category, with a gap between clusters.
        let slots = if stacked { 1.0 } else { bar_series.len().max(1) as f64 };
        let gap = self.fit.gap;
        let bar = band / (slots + gap);

        let mut places = self.places(r, &frame);
        let at = frame.value_at(0.0);
        match frame.horizontal {
            true => places.zero((at, frame.py0), (at, frame.py1)),
            false => places.zero((frame.px0, at), (frame.px1, at)),
        }
        // What the marks over the plot are, for the numbers to keep clear of.
        let mut targets: Vec<f64> = Vec::new();
        if let Some(plan) = plan {
            if !horizontal && !plan.lines.is_empty() {
                // What a target is called stands to the right of the plot.
                places.inside[2] = places.inside[2].min(px1 + size * 0.4);
            }
            // The top of a bar's positive parts.
            let whole = |c: usize| -> f64 {
                (0..n_ser).filter_map(|s| self.value(s, c)).filter(|v| *v > 0.0).sum()
            };
            let end = |arrow: &Arrow, c: usize| {
                let middle = band_start(c) + band / 2.0;
                let Some(s) = arrow.series else {
                    return (middle, whole(c));
                };
                let value = self.value(s, c).unwrap_or(0.0);
                match bar_series.iter().position(|b| *b == s) {
                    Some(k) if !stacked => {
                        (band_start(c) + bar * (k as f64 + 0.5 + gap / 2.0), value.max(0.0))
                    }
                    // Over the whole bar, so its line never runs through the other parts.
                    Some(_) => (middle, whole(c)),
                    None => (middle, frame.as_first(value)),
                }
            };
            targets.extend(plan.lines.iter().map(|l| value_at(l.at)));
            let marks = overlays::marks(&plan, frame.plot(), value_at, end);
            for mark in &marks {
                if let Mark::Line { from, to, .. } = mark {
                    places.mark(*from, *to);
                }
            }
            let axis = (frame.scale.min, frame.scale.max, frame.scale.step);
            self.overlay = Some(Overlay { plot: frame.plot(), axis, marks });
        }

        // The bars, and then their numbers, which keep clear of all of them.
        let mut stacks: Vec<Vec<Part>> = Vec::new();
        let mut ends: Vec<(usize, usize, f64, f64, f64)> = Vec::new();
        for c in (0..n_cat).filter(|_| !bar_series.is_empty()) {
            let total: f64 = (0..n_ser).filter_map(|s| self.value(s, c)).map(f64::abs).sum();
            let (mut pos, mut neg) = (0.0, 0.0);
            let mut parts = Vec::new();
            for (k, &s) in bar_series.iter().enumerate() {
                let Some(raw) = self.value(s, c) else { continue };
                let v = if percent && total > 0.0 { raw / total } else { raw };
                let base = if stacked { if v >= 0.0 { pos } else { neg } } else { 0.0 };
                let (a, b) = (value_at(base), value_at(base + v));
                if stacked {
                    if v >= 0.0 { pos += v } else { neg += v }
                }
                let offset =
                    band_start(c) + bar * gap / 2.0 + if stacked { 0.0 } else { bar * k as f64 };
                let color = self.point_color(s, c);
                if horizontal {
                    self.rect(a, offset, b - a, bar, &color);
                    places.bar([a, offset, b, offset + bar]);
                } else {
                    self.rect(offset, b, bar, a - b, &color);
                    places.bar([offset, b, offset + bar, a]);
                }
                if stacked {
                    let (ink, text) = (self.ink_on(&color), self.numbers[s].label(raw));
                    parts.push(Part { series: s, from: a, to: b, ink, text });
                } else {
                    ends.push((s, c, a, b, offset));
                }
            }
            stacks.push(parts);
        }
        if labels && stacked {
            for (c, parts) in stacks.iter().enumerate() {
                let at = (band_start(c) + bar * gap / 2.0, bar);
                self.stack_numbers(&mut places, c, parts, (at.0, at.1, band - bar), horizontal);
            }
            // Those of large parts stand in all of them or in none, or it looks like a mistake.
            self.turns += match self.stacked {
                [0, _] => 0.0,
                [_, 0] => 0.1,
                [out, _] => 0.3 + 0.02 * out as f64,
            };
        }

        // The lines of the chart, before any number has to keep clear of them.
        let x_at = |c: usize| band_start(c) + band / 2.0;
        let drawn = if area { &all } else { &line_series };
        for &s in drawn {
            for c in 1..n_cat {
                if let (Some(v), Some(w)) = (self.value(s, c - 1), self.value(s, c)) {
                    places.line((x_at(c - 1), point_at(s, v)), (x_at(c), point_at(s, w)));
                }
            }
        }
        if labels && horizontal && !stacked && bar < size * 1.05 {
            // The numbers of two bars nearly touch.
            self.turns += 0.2;
        }
        // The numbers of the columns stand in them where those over them would meet a line or its number.
        let inner = !horizontal
            && !line_series.is_empty()
            && ends.iter().any(|(s, c, a, b, offset)| {
                let v = self.value(*s, *c).unwrap_or(0.0);
                let (w, h) = self.number_size(&self.numbers[*s].label(v));
                let off = if self.fit.turned { size * 0.45 + h / 2.0 } else { size * OFF_BAR };
                let y = if b > a { b + off } else { b - off };
                let (x, w, h) = (offset + bar / 2.0, w / 2.0, h / 2.0 + size * 0.2);
                let own = [x - w, y - h, x + w, y + h];
                places.meets_line(&own)
                    || line_series.iter().any(|l| {
                        self.value(*l, *c).is_some_and(|v| {
                            // Its number stands over it, and may go under it.
                            (point_at(*l, v) - y).abs() < h + size * 0.6
                        })
                    })
            });
        // The top of the column at each category, where that keeps its number to itself.
        let mut tops = vec![f64::INFINITY; n_cat];
        for (_, c, a, b, _) in ends.iter().filter(|_| inner) {
            tops[*c] = tops[*c].min(a.min(*b));
        }
        for (s, c, a, b, offset) in ends.into_iter().filter(|_| labels) {
            let v = self.value(s, c).unwrap_or(0.0);
            let text = self.numbers[s].label(v);
            let (w, h) = self.number_size(&text);
            let (across, way) = (offset + bar / 2.0, if v < 0.0 { -1.0 } else { 1.0 });
            let ink = self.ink_on(&self.point_color(s, c));
            // Beyond the end of the bar, whichever way it goes; past a target there; or inside.
            let (spots, long) = if horizontal {
                let off = size * 0.4 + w / 2.0;
                let first = b + way * off;
                let mut along = vec![first];
                along.extend(targets.iter().map(|t| t + way * off).filter(|x| {
                    let past = (x - first) * way;
                    past > 0.0 && past < w + size
                }));
                let mut spots: Vec<Spot> =
                    along.into_iter().map(|x| Spot::beside(x, across)).collect();
                if (b - a).abs() > w + size * 0.8 && bar >= h {
                    spots.push(Spot::on(b - way * off, across, ink));
                }
                (spots, off)
            } else {
                let off = if self.fit.turned { size * 0.45 + h / 2.0 } else { size * OFF_BAR };
                let first = b - way * off;
                let mut along = vec![first];
                along.extend(targets.iter().map(|t| t - way * (off - size * 0.1)).filter(|y| {
                    let past = (first - y) * way;
                    past > 0.0 && past < h + size
                }));
                let mut spots: Vec<Spot> =
                    along.into_iter().map(|y| Spot::beside(across, y)).collect();
                // Better close to the edges of the column than over a line.
                let air = if inner { 0.2 } else { 0.6 };
                if (b - a).abs() > h + size * air && bar >= w + size * 0.2 {
                    // Lower in it where a target runs through the first.
                    let deep = (b - a).abs() - h / 2.0 - size * air.min(0.3) / 2.0;
                    let most = b + way * deep;
                    let all = [b + way * off.min(deep), (b + way * off + most) / 2.0, most];
                    let from = if within || inner { 0 } else { spots.len() };
                    let inside = all.map(|y| Spot::on(across, y, ink.clone()));
                    spots.splice(from..from, inside);
                }
                (spots, off)
            };
            let from = if horizontal { (b + way * long, across) } else { (across, b - way * long) };
            self.number(&mut places, (s, c), &text, from, &spots, Ground::Clear);
        }

        // Areas from the zero line, broken where a value is missing.
        for s in painted(self.chart).into_iter().filter(|_| area) {
            let color = self.colors.series(s);
            let mut run: Vec<(f64, f64)> = Vec::new();
            for c in 0..=n_cat {
                match (c < n_cat).then(|| self.value(s, c)).flatten() {
                    Some(v) => run.push((x_at(c), value_at(v))),
                    None if run.is_empty() => {}
                    None => {
                        let mut d = format!("M {} {} ", f(run[0].0), f(zero));
                        for (x, y) in &run {
                            let _ = write!(d, "L {} {} ", f(*x), f(*y));
                        }
                        let _ = write!(d, "L {} {} Z", f(run[run.len() - 1].0), f(zero));
                        let _ = write!(
                            self.out,
                            "<path d=\"{d}\" fill=\"{}\" fill-opacity=\"{AREA_OPACITY}\"/>",
                            esc(&color)
                        );
                        run.clear();
                    }
                }
            }
        }

        // Lines, broken at gaps, with a marker on each highlighted point.
        for &s in &line_series {
            let color = self.colors.series(s);
            let mut d = String::new();
            let mut pen_down = false;
            for c in 0..n_cat {
                match self.value(s, c) {
                    Some(v) => {
                        let pen = if pen_down { "L" } else { "M" };
                        let _ = write!(d, "{pen} {} {} ", f(x_at(c)), f(point_at(s, v)));
                        pen_down = true;
                    }
                    None => pen_down = false,
                }
            }
            let _ = write!(
                self.out,
                "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"3\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
                d.trim_end(),
                esc(&color)
            );
            for c in (0..n_cat).filter(|c| self.colors.highlighting() && self.colors.picked(*c)) {
                let Some(v) = self.value(s, c) else { continue };
                let _ = write!(
                    self.out,
                    "<circle cx=\"{}\" cy=\"{}\" r=\"4.67\" fill=\"{}\"/>",
                    f(x_at(c)),
                    f(point_at(s, v)),
                    esc(&self.theme.accent)
                );
            }
        }

        // The numbers of the points, from the highest down: over it, or under it for the lowest.
        for c in (0..n_cat).filter(|_| labels && !drawn.is_empty()) {
            let mut points: Vec<(usize, f64)> =
                drawn.iter().filter_map(|&s| Some((s, point_at(s, self.value(s, c)?)))).collect();
            points.sort_by(|a, b| a.1.total_cmp(&b.1));
            let last = points.len().saturating_sub(1);
            let all: Vec<f64> = points.iter().map(|p| p.1).collect();
            let mut above = f64::NEG_INFINITY;
            for (i, (s, y)) in points.into_iter().enumerate() {
                let Some(v) = self.value(s, c) else { continue };
                let (x, off) = (x_at(c), size * OFF_LINE);
                let mut ways = vec![-1.0, 1.0, -1.6, 1.6, 2.2, 2.8];
                if i == last && i > 0 && !area {
                    ways.swap(0, 1);
                }
                // The numbers stand in the order of their points, or they would seem to change places.
                // One beyond another point would be read as that one's.
                let near = |at: f64| {
                    let edge = at + if at > y { size * 0.2 } else { size * -0.2 };
                    let (from, to) = (edge.min(y), edge.max(y));
                    all.iter().all(|o| (o - y).abs() < 1.0 || *o < from || *o > to)
                };
                let ways = ways.into_iter().map(|by| y + off * by);
                let ways = ways.filter(|y| *y > above && near(*y));
                let mut spots: Vec<Spot> = ways.map(|y| Spot::beside(x, y)).collect();
                // On top of a column that its point is in, it would be read as the column's.
                for spot in spots.iter_mut().filter(|s| y > tops[c] && s.at.1 < tops[c]) {
                    spot.cost = 0.7;
                }
                if self.overlay.is_some() {
                    // Off to the side of an arrow that stands on its point.
                    let aside = self.width(&self.numbers[s].label(v)) / 2.0 + size * 0.4;
                    let by = [(aside, -off), (-aside, -off), (aside, off), (-aside, off)];
                    let by = by.into_iter().filter(|(_, by)| y + by > above && near(y + by));
                    spots.extend(by.map(|(aside, by)| Spot::beside(x + aside, y + by)));
                }
                let ground = match area {
                    true => Ground::Areas,
                    false => Ground::Bars,
                };
                let text = self.numbers[s].label(v);
                self.number(&mut places, (s, c), &text, (x, y - off), &spots, ground);
                if let Some(put) = self.puts.last().filter(|p| p.shown) {
                    above = y - off + put.by.1;
                }
            }
        }

        // The category axis line at zero.
        if horizontal {
            self.line(zero, py0, zero, py1, &structure, " stroke-width=\"1\"");
        } else {
            self.line(px0, zero, px1, zero, &structure, " stroke-width=\"1\"");
        }
    }
}

/// How much of an area's color covers what is behind it.
pub(crate) const AREA_OPACITY: f64 = 0.85;

/// Whether a number in the row went so far from its part that nobody could tell whose it is.
fn row_strays(row: &[(f64, f64)], kept: &[usize], thin: &[(&Part, f64)], most: f64) -> bool {
    row.iter().zip(kept).any(|((at, long), i)| (at - thin[*i].1).abs() > most.max(*long * 2.0))
}

/// Where the number of a bar or point went, for the file to have it there too.
#[derive(Clone, Debug)]
pub(crate) struct Put {
    pub(crate) series: usize,
    pub(crate) category: usize,
    /// How far it went from where the file would have it, in pixels.
    pub(crate) by: (f64, f64),
    pub(crate) ink: String,
    pub(crate) plate: bool,
    /// Not where it had no room.
    pub(crate) shown: bool,
}
