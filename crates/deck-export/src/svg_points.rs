//! Scatter and bubble charts on the canvas.

use std::fmt::Write;

use crate::points::{self, Scale};
use crate::svg_chart::{Drawing, f, ticks};
use crate::xml::esc;
use deck_model::model::Rect;

/// How much of a bubble's colour covers what is behind it.
pub(crate) const BUBBLE_OPACITY: f64 = 0.75;

impl Drawing<'_> {
    /// Whether there was anything to draw, and room for it.
    pub(crate) fn points(&mut self, r: &Rect) -> bool {
        let Some(plot) = points::plot(self.chart, r) else { return false };
        self.plot = [plot.x0, plot.y0, plot.x1, plot.y1];
        let size = self.size;
        let (structure, muted) = (self.theme.structure.clone(), self.theme.muted.clone());
        let steps = |s: &Scale| ticks(s.min, s.max, s.step).collect::<Vec<_>>();
        let grid = " stroke-width=\"0.67\" stroke-opacity=\"0.2\"";
        for v in steps(&plot.up) {
            let y = plot.y1 - (v - plot.up.min) / (plot.up.max - plot.up.min) * (plot.y1 - plot.y0);
            self.line(plot.x0, y, plot.x1, y, &structure, grid);
            let text = plot.up.numbers.text(v);
            self.text(plot.x0 - size * 0.5, y + size * 0.35, "end", &muted, &text);
        }
        for v in steps(&plot.across) {
            let part = (v - plot.across.min) / (plot.across.max - plot.across.min);
            let x = plot.x0 + part * (plot.x1 - plot.x0);
            let text = plot.across.numbers.text(v);
            self.text(x, plot.y1 + size * 1.3, "middle", &muted, &text);
        }
        self.line(plot.x0, plot.y1, plot.x1, plot.y1, &structure, " stroke-width=\"1\"");
        // The columns' names say what each axis counts.
        let middle = (plot.x0 + plot.x1) / 2.0;
        self.text(middle, plot.y1 + size * 2.9, "middle", &muted, &plot.across.name);
        let (x, y) = (r.x * crate::svg::PX + size, (plot.y0 + plot.y1) / 2.0);
        let _ = write!(
            self.out,
            "<text transform=\"translate({} {}) rotate(-90)\" text-anchor=\"middle\" fill=\"{}\">{}</text>",
            f(x),
            f(y),
            esc(&muted),
            esc(&plot.up.name)
        );

        // The largest first, so a small bubble is never hidden.
        let mut order: Vec<usize> =
            (0..plot.marks.len()).filter(|i| plot.marks[*i].is_some()).collect();
        let radius = |i: &usize| plot.marks[*i].map_or(0.0, |m| m.r);
        order.sort_by(|a, b| radius(b).total_cmp(&radius(a)));
        for i in order {
            let Some(mark) = plot.marks[i] else { continue };
            let opacity = if mark.r == points::POINT { 1.0 } else { BUBBLE_OPACITY };
            let _ = write!(
                self.out,
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" fill-opacity=\"{opacity}\"/>",
                f(mark.x),
                f(mark.y),
                f(mark.r),
                esc(&self.point_color(0, i))
            );
            if self.chart.spec.labels {
                let name = self.chart.categories[i].clone();
                let width = self.width(&name);
                let at = points::name_box(&mark, mark.side, width, size);
                let ink = self.theme.text.clone();
                self.label(at.0, at.1 + size * 0.9, "start", &ink, &name);
            }
        }
        true
    }
}
