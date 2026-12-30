//! Charts PowerPoint has no classic type for, worked out from their rows once for every renderer:
//! a waterfall and a funnel are stacked bars standing on bars nobody sees.

use deck_model::layout::ChartScene;
use deck_model::numbers::NumberFormat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    /// A bar from zero: the sum so far, or the start of a chart that ends in one.
    Total,
    Rise,
    Fall,
}

/// One bar of a waterfall, from the sum before it to the sum after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub from: f64,
    pub to: f64,
    pub kind: StepKind,
}

impl Step {
    pub fn low(&self) -> f64 {
        self.from.min(self.to)
    }

    pub fn high(&self) -> f64 {
        self.from.max(self.to)
    }

    /// What the bar stands for: a total's sum, or the change of a step.
    pub fn value(&self) -> f64 {
        self.to - self.from
    }

    /// Whether the bar passes through zero, so PowerPoint stacks it from two parts.
    pub fn crosses(&self) -> bool {
        self.low() < 0.0 && self.high() > 0.0
    }
}

/// A sum without what adding decimals leaves behind, so 0.3 less 0.1 less 0.2 is nothing.
pub fn settled(sum: f64) -> f64 {
    let places = 1e12;
    if sum.abs() < 1e3 { (sum * places).round() / places + 0.0 } else { sum }
}

/// The bars of a waterfall; `None` where a value is missing.
pub fn steps(chart: &ChartScene) -> Vec<Option<Step>> {
    let mut sum = 0.0;
    (0..chart.categories.len())
        .map(|i| {
            if chart.totals.contains(&i) {
                return Some(Step { from: 0.0, to: sum, kind: StepKind::Total });
            }
            let value = chart.series.first()?.values.get(i).copied().flatten()?;
            let from = sum;
            sum = settled(sum + value);
            let kind = if i == 0 && !chart.totals.is_empty() {
                StepKind::Total
            } else if value < 0.0 {
                StepKind::Fall
            } else {
                StepKind::Rise
            };
            Some(Step { from, to: sum, kind })
        })
        .collect()
}

/// The lengths of a funnel's bars, and the longest; nothing is below zero.
pub fn stages(chart: &ChartScene) -> (Vec<Option<f64>>, f64) {
    let values: Vec<Option<f64>> = match chart.series.first() {
        Some(s) => s.values.iter().map(|v| v.map(|v| v.max(0.0))).collect(),
        None => Vec::new(),
    };
    let longest = values.iter().flatten().copied().fold(0.0, f64::max);
    (values, longest)
}

/// A step's label: a change with its sign, a total without a plus.
pub fn step_text(numbers: &NumberFormat, step: &Step) -> String {
    let text = numbers.label(step.value());
    if step.kind == StepKind::Rise { format!("+{text}") } else { text }
}
