//! Connectors: a line or arrow between two elements or points, drawn from the places of what it
//! joins, so it follows them when they move.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::fit;
use crate::layout::{Color, TextStyle};
use crate::model::{End, Rect};

/// The side of an element a connector meets, at its middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Top,
    Left,
    Bottom,
    Right,
}

impl Side {
    pub const ALL: [(&str, Side); 4] = [
        ("top", Side::Top),
        ("left", Side::Left),
        ("bottom", Side::Bottom),
        ("right", Side::Right),
    ];

    pub fn named(name: &str) -> Option<Side> {
        Side::ALL.iter().find(|(n, _)| *n == name).map(|(_, side)| *side)
    }

    pub fn name(self) -> &'static str {
        Side::ALL.iter().find(|(_, s)| *s == self).expect("every side has a name").0
    }
}

/// Where an end is attached: the element it follows and the side it meets.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Glue {
    pub element: String,
    pub side: Side,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorScene {
    /// The corners of the line in inches, from start to end: two for a straight line, four for one
    /// with an elbow.
    pub points: Vec<(f64, f64)>,
    pub start: Option<Glue>,
    pub end: Option<Glue>,
    pub start_arrow: bool,
    pub end_arrow: bool,
    pub color: Color,
    pub dashed: bool,
    /// In points.
    pub weight: f64,
    /// Whether it takes an elbow where its ends are not level.
    #[serde(skip)]
    pub elbow: bool,
    /// The words beside the line, near its start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<Label>,
}

/// Words beside a line.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Label {
    pub text: String,
    pub style: TextStyle,
    /// The box they stand in, which is as wide as they are.
    pub rect: Rect,
}

impl Label {
    /// Beside the first stretch of a line: over a level one, and right of one that goes up or down.
    fn beside(points: &[(f64, f64)], text: &str, style: TextStyle) -> Self {
        let ((x0, y0), (x1, y1)) = (points[0], points[1]);
        let w = fit::width(text, style.set()) + 0.02;
        let h = style.size * fit::LINE_HEIGHT / 72.0;
        let gap = 0.04;
        let rect = if (y0 - y1).abs() < 0.005 {
            let x = if x1 < x0 { x0 - gap - w } else { x0 + gap };
            Rect { x, y: y0 - h - gap / 2.0, w, h }
        } else {
            let y = if y1 > y0 { y0 + gap } else { y0 - gap - h };
            Rect { x: x0 + 0.06, y, w, h }
        };
        Self { text: text.into(), style, rect }
    }
}

impl ConnectorScene {
    /// The box around the line.
    pub fn bounds(&self) -> Rect {
        let xs = || self.points.iter().map(|p| p.0);
        let ys = || self.points.iter().map(|p| p.1);
        let (x, y) = (xs().fold(f64::INFINITY, f64::min), ys().fold(f64::INFINITY, f64::min));
        Rect {
            x,
            y,
            w: xs().fold(f64::NEG_INFINITY, f64::max) - x,
            h: ys().fold(f64::NEG_INFINITY, f64::max) - y,
        }
    }

    /// Follow an element it is attached to, whose top stays where it is and whose height grew by
    /// `taller` inches, or shrank.
    pub fn follow(&mut self, element: &str, taller: f64) {
        let moved = |glue: &Option<Glue>| match glue {
            Some(g) if g.element == element => match g.side {
                Side::Top => 0.0,
                Side::Bottom => taller,
                Side::Left | Side::Right => taller / 2.0,
            },
            _ => 0.0,
        };
        let (a, b) = (moved(&self.start), moved(&self.end));
        let [mut p, .., mut q] = *self.points.as_slice() else { return };
        if a == 0.0 && b == 0.0 {
            return;
        }
        // Both ends leave by sides that face each other.
        let sideways = [&self.start, &self.end]
            .into_iter()
            .flatten()
            .any(|g| matches!(g.side, Side::Left | Side::Right));
        p.1 += a;
        q.1 += b;
        self.points = match (&self.start, &self.end) {
            (Some(a), Some(b)) if self.elbow => bent(p, a.side, q, b.side),
            _ => route(p, q, sideways, self.elbow),
        };
        if let Some(label) = self.label.take() {
            self.label = Some(Label::beside(&self.points, &label.text, label.style));
        }
    }

    /// Whether the line leaves its start sideways (an elbow) rather than up or down.
    pub fn sideways(&self) -> bool {
        self.points.len() < 3 || self.points[0].1 == self.points[1].1
    }
}

/// What a connector can join: an element's box, and its outline when it is a shape.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub rect: Rect,
    pub preset: Option<String>,
}

impl Target {
    /// Where a line meets this side: on the outline, at the connection point PowerPoint has there.
    fn meets(&self, side: Side) -> (f64, f64) {
        let r = &self.rect;
        // The arrow heads and points are half the shorter side deep, as the presets default to.
        let half = r.w.min(r.h) / 2.0;
        let (mut x, mut y) = (r.w / 2.0, r.h / 2.0);
        match side {
            Side::Top => y = 0.0,
            Side::Bottom => y = r.h,
            Side::Left => x = 0.0,
            Side::Right => x = r.w,
        }
        let level = matches!(side, Side::Left | Side::Right);
        match (self.preset.as_deref().unwrap_or("rect"), side) {
            ("triangle", Side::Left) => x = r.w / 4.0,
            ("triangle", Side::Right) => x = r.w * 0.75,
            ("rtTriangle", Side::Top) => x = 0.0,
            ("rtTriangle", Side::Right) => x = r.w / 2.0,
            ("pentagon", _) if level => y = r.h * 0.382,
            ("chevron", Side::Left) => x = half,
            ("homePlate", _) if !level => x = (r.w - half) / 2.0,
            ("rightArrow", _) if !level => x = r.w - half,
            ("leftArrow", _) if !level => x = half,
            ("upArrow", _) if level => y = half,
            ("downArrow", _) if level => y = r.h - half,
            _ => {}
        }
        (r.x + x, r.y + y)
    }
}

/// How a connector looks and runs. With no `elbow` given, a line between two elements that are not
/// level takes one, and a line to a point runs straight.
pub struct Look {
    pub color: Color,
    pub elbow: Option<bool>,
    pub dashed: bool,
    pub weight: f64,
    /// The sides it leaves by and arrives at, when it says.
    pub sides: (Option<Side>, Option<Side>),
    pub label: Option<(String, TextStyle)>,
}

/// The corners of a line between two points, with an elbow unless they are level.
fn route(p: (f64, f64), q: (f64, f64), sideways: bool, elbow: bool) -> Vec<(f64, f64)> {
    let level = if sideways { (p.1 - q.1).abs() < 0.02 } else { (p.0 - q.0).abs() < 0.02 };
    if !elbow || level {
        vec![p, q]
    } else if sideways {
        let x = (p.0 + q.0) / 2.0;
        vec![p, (x, p.1), (x, q.1), q]
    } else {
        let y = (p.1 + q.1) / 2.0;
        vec![p, (p.0, y), (q.0, y), q]
    }
}

/// How far a line goes out before it turns back, in inches.
const OUT: f64 = 0.17;

/// The corners of a line with an elbow between two sides that need not face each other.
fn bent(p: (f64, f64), a: Side, q: (f64, f64), b: Side) -> Vec<(f64, f64)> {
    let level = |s: Side| matches!(s, Side::Left | Side::Right);
    match (level(a), level(b)) {
        (true, false) => vec![p, (q.0, p.1), q],
        (false, true) => vec![p, (p.0, q.1), q],
        (true, true) => {
            let x = match (a, b) {
                (Side::Right, Side::Right) => p.0.max(q.0) + OUT,
                (Side::Left, Side::Left) => p.0.min(q.0) - OUT,
                _ if (p.1 - q.1).abs() < 0.02 => return vec![p, q],
                _ => (p.0 + q.0) / 2.0,
            };
            vec![p, (x, p.1), (x, q.1), q]
        }
        (false, false) => {
            let y = match (a, b) {
                (Side::Bottom, Side::Bottom) => p.1.max(q.1) + OUT,
                (Side::Top, Side::Top) => p.1.min(q.1) - OUT,
                _ if (p.0 - q.0).abs() < 0.02 => return vec![p, q],
                _ => (p.1 + q.1) / 2.0,
            };
            vec![p, (p.0, y), (q.0, y), q]
        }
    }
}

/// Work out a connector's line. The error completes the sentence "Connector `id` ...".
pub fn lay_out(
    from: &End,
    to: &End,
    arrow: Option<&str>,
    look: Look,
    targets: &HashMap<String, Target>,
) -> Result<ConnectorScene, String> {
    let target = |end: &End| match end {
        End::Point { x, y } => {
            Ok(Target { rect: Rect { x: *x, y: *y, w: 0.0, h: 0.0 }, preset: None })
        }
        End::Element { element } => targets
            .get(element.as_str())
            .cloned()
            .ok_or(format!("is not drawn, because the slide has no element `{element}` to join")),
    };
    let (from_at, to_at) = (target(from)?, target(to)?);
    let (a, b) = (from_at.rect, to_at.rect);
    let glued = |end: &End| matches!(end, End::Element { .. });
    // The line leaves by the sides that face each other across the wider gap.
    let gap = |a0: f64, a1: f64, b0: f64, b1: f64| (b0 - a1).max(a0 - b1);
    let across = gap(a.x, a.x + a.w, b.x, b.x + b.w);
    let down = gap(a.y, a.y + a.h, b.y, b.y + b.h);
    let sideways = across >= down;
    let mid = |r: &Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let ((ax, ay), (bx, by)) = (mid(&a), mid(&b));
    let (sa, sb) = match (sideways, if sideways { bx >= ax } else { by >= ay }) {
        (true, true) => (Side::Right, Side::Left),
        (true, false) => (Side::Left, Side::Right),
        (false, true) => (Side::Bottom, Side::Top),
        (false, false) => (Side::Top, Side::Bottom),
    };
    let (own_a, own_b) = look.sides;
    let (sa, sb) = (own_a.unwrap_or(sa), own_b.unwrap_or(sb));
    let (p, q) = (from_at.meets(sa), to_at.meets(sb));
    let elbow = look.elbow.unwrap_or(glued(from) && glued(to));
    let points = match own_a.or(own_b) {
        Some(_) if elbow => bent(p, sa, q, sb),
        _ => route(p, q, sideways, elbow),
    };
    let glue = |end: &End, side| match end {
        End::Element { element } => Some(Glue { element: element.clone(), side }),
        End::Point { .. } => None,
    };
    let (start_arrow, end_arrow) = match arrow {
        None | Some("end") => (false, true),
        Some("start") => (true, false),
        Some("both") => (true, true),
        Some("none") => (false, false),
        Some(other) => {
            return Err(format!(
                "is not drawn, because its arrow is `{other}`; use end, start, both or none"
            ));
        }
    };
    let label = look.label.map(|(text, style)| Label::beside(&points, &text, style));
    Ok(ConnectorScene {
        label,
        points,
        start: glue(from, sa),
        end: glue(to, sb),
        start_arrow,
        end_arrow,
        color: look.color,
        dashed: look.dashed,
        weight: look.weight,
        elbow,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_follows_an_element_that_gets_shorter() {
        let end = |id: &str| End::Element { element: id.into() };
        let place = |x, y| Target { rect: Rect { x, y, w: 2.0, h: 1.0 }, preset: None };
        let at = [(5.0, 0.0), (5.0, 3.0), (0.5, 4.0), (0.0, 4.0)];
        for ((x, y), elbow) in at.into_iter().flat_map(|at| [(at, None), (at, Some(false))]) {
            let look = || Look {
                color: "#000000".into(),
                elbow,
                dashed: false,
                weight: 1.25,
                sides: (None, None),
                label: None,
            };
            let mut targets =
                HashMap::from([("a".into(), place(0.0, 0.0)), ("b".into(), place(x, y))]);
            let mut line = lay_out(&end("a"), &end("b"), None, look(), &targets).unwrap();
            line.follow("a", -0.4);
            targets.get_mut("a").unwrap().rect.h = 0.6;
            assert_eq!(line, lay_out(&end("a"), &end("b"), None, look(), &targets).unwrap());
        }
    }

    fn join(from: &str, to: &str, arrow: Option<&str>) -> Result<ConnectorScene, String> {
        let r = |x, y| Target { rect: Rect { x, y, w: 2.0, h: 1.0 }, preset: None };
        let boxes = HashMap::from([
            ("a".to_string(), r(1.0, 1.0)),
            ("right".to_string(), r(5.0, 1.0)),
            ("low".to_string(), r(5.0, 3.0)),
            ("under".to_string(), r(1.5, 4.0)),
        ]);
        let end = |s: &str| End::Element { element: s.into() };
        let look = Look {
            color: "#000000".into(),
            elbow: None,
            dashed: false,
            weight: 1.25,
            sides: (None, None),
            label: None,
        };
        lay_out(&end(from), &end(to), arrow, look, &boxes)
    }

    #[test]
    fn a_line_joins_the_facing_sides() {
        let c = join("a", "right", None).unwrap();
        assert_eq!(c.points, [(3.0, 1.5), (5.0, 1.5)]);
        assert!(c.end_arrow && !c.start_arrow);
        let back = join("right", "a", Some("both")).unwrap();
        assert_eq!(back.points, [(5.0, 1.5), (3.0, 1.5)]);
        assert_eq!(back.start.unwrap().side, Side::Left);
        // Not level: an elbow halfway.
        let c = join("a", "low", None).unwrap();
        assert_eq!(c.points, [(3.0, 1.5), (4.0, 1.5), (4.0, 3.5), (5.0, 3.5)]);
        let c = join("a", "under", None).unwrap();
        assert_eq!(c.points, [(2.0, 2.0), (2.0, 3.0), (2.5, 3.0), (2.5, 4.0)]);
        assert!(!c.sideways());
    }

    #[test]
    fn a_line_meets_the_outline_of_a_shape() {
        let at = |preset: &str, side| {
            let rect = Rect { x: 1.0, y: 1.0, w: 4.0, h: 2.0 };
            Target { rect, preset: Some(preset.into()) }.meets(side)
        };
        assert_eq!(at("ellipse", Side::Left), (1.0, 2.0));
        assert_eq!(at("triangle", Side::Right), (4.0, 2.0));
        assert_eq!(at("rtTriangle", Side::Top), (1.0, 1.0));
        assert_eq!(at("chevron", Side::Left), (2.0, 2.0));
        assert_eq!(at("homePlate", Side::Bottom), (2.5, 3.0));
        assert_eq!(at("rightArrow", Side::Top), (4.0, 1.0));
        assert_eq!(at("downArrow", Side::Left), (1.0, 2.0));
    }

    #[test]
    fn a_missing_end_or_an_unknown_arrow_says_so() {
        assert!(join("a", "gone", None).unwrap_err().contains("no element `gone`"));
        assert!(join("a", "low", Some("fancy")).unwrap_err().contains("fancy"));
    }
}
