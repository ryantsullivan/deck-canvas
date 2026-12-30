//! Where the words of a chart go. Every number and name is measured before it has a place, and a
//! place counts only when it is clear of the words before it and of the bars it is not about.

/// The left, top, right and bottom of something, in pixels.
pub(crate) type Area = [f64; 4];
type Point = (f64, f64);

fn meet(a: &Area, b: &Area) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// Whether a line touches an area.
fn crosses((a, b): (Point, Point), area: &Area) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut from, mut to) = (0.0f64, 1.0f64);
    // What is left of the line inside each edge.
    for (step, room) in
        [(-dx, a.0 - area[0]), (dx, area[2] - a.0), (-dy, a.1 - area[1]), (dy, area[3] - a.1)]
    {
        if step == 0.0 {
            if room < 0.0 {
                return false;
            }
        } else if step < 0.0 {
            from = from.max(room / step);
        } else {
            to = to.min(room / step);
        }
    }
    from <= to
}

/// Somewhere a number could go: its middle, and the ink it has when it lies on its own bar.
#[derive(Clone, Debug)]
pub(crate) struct Spot {
    pub(crate) at: Point,
    pub(crate) ink: Option<String>,
    /// What speaks against it, whatever else is there.
    pub(crate) cost: f64,
}

impl Spot {
    pub(crate) fn beside(x: f64, y: f64) -> Self {
        Spot { at: (x, y), ink: None, cost: 0.0 }
    }

    pub(crate) fn on(x: f64, y: f64, ink: String) -> Self {
        Spot { at: (x, y), ink: Some(ink), cost: 0.0 }
    }
}

/// What is on the plot already.
#[derive(Default)]
pub(crate) struct Places {
    /// No word goes past it.
    pub(crate) inside: Area,
    words: Vec<Area>,
    bars: Vec<Area>,
    lines: Vec<(Point, Point)>,
    /// Lines over the plot, which a number does not even touch.
    marks: Vec<(Point, Point)>,
    /// The line at zero, which the bars themselves cover.
    zero: Option<(Point, Point)>,
}

impl Places {
    pub(crate) fn within(inside: Area) -> Self {
        Places { inside, ..Places::default() }
    }

    pub(crate) fn bar(&mut self, [x0, y0, x1, y1]: Area) {
        self.bars.push([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]);
    }

    pub(crate) fn line(&mut self, from: Point, to: Point) {
        self.lines.push((from, to));
    }

    pub(crate) fn mark(&mut self, from: Point, to: Point) {
        self.marks.push((from, to));
    }

    /// Whether a line of the chart runs through an area.
    pub(crate) fn meets_line(&self, area: &Area) -> bool {
        self.lines.iter().any(|l| crosses(*l, area))
    }

    pub(crate) fn zero(&mut self, from: Point, to: Point) {
        self.zero = Some((from, to));
    }

    /// The first of the `spots` that costs the least for a number of `size` (wide and tall), and
    /// whether it needs a plate there. `over` is for the numbers of lines, which may stand on bars.
    /// `None` when each of them covers another word or leaves the chart.
    pub(crate) fn choose(
        &mut self,
        spots: &[Spot],
        size: Point,
        over: bool,
    ) -> Option<(usize, bool)> {
        let mut best: Option<(usize, bool, f64, Area)> = None;
        for (i, Spot { at: (x, y), ink, cost: own_cost }) in spots.iter().enumerate() {
            let area = |aside: f64, up: f64| {
                let (w, h) = (size.0 / 2.0 + aside, size.1 / 2.0 + up);
                [x - w, y - h, x + w, y + h]
            };
            // A little air between two numbers, and more where they may have plates.
            let air = size.1.min(size.0);
            let (own, wide) =
                (area(0.0, 0.0), area(air * 0.3, air * if over { 0.25 } else { 0.09 }));
            let [x0, y0, x1, y1] = self.inside;
            let leaves =
                own[0] < x0 - 0.5 || own[1] < y0 - 0.5 || own[2] > x1 + 0.5 || own[3] > y1 + 0.5;
            if leaves || self.words.iter().any(|w| meet(w, &wide)) {
                continue;
            }
            let on_bar = ink.is_none() && self.bars.iter().any(|b| meet(b, &own));
            if on_bar && !over {
                continue;
            }
            let zero = self.zero.iter().filter(|_| ink.is_none());
            let on_line = self.lines.iter().chain(zero).any(|l| crosses(*l, &own));
            // A comma hangs below its line.
            let on_mark = self.marks.iter().any(|l| crosses(*l, &area(0.0, air * 0.25)));
            let on_line = on_line || on_mark;
            let cost = own_cost
                + i as f64 * 0.1
                + f64::from(u8::from(on_bar)) * 0.5
                + f64::from(u8::from(on_line));
            if best.as_ref().is_none_or(|b| cost < b.2) {
                best = Some((i, on_bar || on_line, cost, own));
            }
        }
        let (i, plate, _, own) = best?;
        self.words.push(own);
        Some((i, plate))
    }
}

/// Things in a row, each at `at` and `long`: move them as little as it takes to stand clear of each
/// other between two edges. They keep their order. `false` when there is no room for all.
pub(crate) fn spread(row: &mut [(f64, f64)], (from, to): (f64, f64)) -> bool {
    if row.iter().map(|r| r.1).sum::<f64>() > to - from {
        return false;
    }
    let mut free = from;
    for (at, long) in row.iter_mut() {
        *at = at.max(free + *long / 2.0);
        free = *at + *long / 2.0;
    }
    let mut free = to;
    for (at, long) in row.iter_mut().rev() {
        *at = at.min(free - *long / 2.0);
        free = *at - *long / 2.0;
    }
    true
}

/// `text`, cut to `room` with an ellipsis.
pub(crate) fn cut(text: &str, room: f64, wide: impl Fn(&str) -> f64) -> String {
    let mut text = text.to_string();
    if wide(&text) <= room {
        return text;
    }
    let mut kept: Vec<char> = text.chars().collect();
    while wide(&text) > room && kept.pop().is_some() {
        text = format!("{}…", kept.iter().collect::<String>().trim_end());
    }
    text
}

/// A name on as many lines of `room` as it takes, `most` at most, and whether that cut it.
pub(crate) fn wrapped(
    name: &str,
    room: f64,
    most: usize,
    wide: impl Fn(&str) -> f64,
) -> (Vec<String>, bool) {
    let mut lines: Vec<String> = Vec::new();
    for word in name.split_whitespace() {
        let longer = lines.last().map(|l| format!("{l} {word}"));
        match (longer, lines.last_mut()) {
            (Some(longer), Some(last)) if wide(&longer) <= room => *last = longer,
            _ => lines.push(word.to_string()),
        }
    }
    let mut short = false;
    if lines.len() > most.max(1) {
        // The last line takes what is left, as far as it goes.
        let rest = lines.split_off(most.max(1) - 1).join(" ");
        lines.push(rest);
    }
    for line in &mut lines {
        let fits = cut(line, room, &wide);
        short |= fits != *line;
        *line = fits;
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    (lines, short)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(t: &str) -> f64 {
        t.chars().count() as f64 * 10.0
    }

    #[test]
    fn a_number_keeps_clear_of_words_and_bars() {
        let mut places = Places::within([0.0, 0.0, 200.0, 100.0]);
        places.bar([100.0, 100.0, 140.0, 20.0]);
        let spot = Spot::beside;
        // The first is on the bar, the second leaves the chart.
        let spots = [spot(100.0, 50.0), spot(10.0, 50.0), spot(60.0, 50.0)];
        assert_eq!(places.choose(&spots, (40.0, 10.0), false), Some((2, false)));
        assert_eq!(places.choose(&spots, (40.0, 10.0), false), None);
        // A line's number may stand on a bar, on a plate.
        assert_eq!(places.choose(&spots, (30.0, 10.0), true), Some((0, true)));
        // One that a line runs through goes where it does not.
        places.line((0.0, 80.0), (200.0, 80.0));
        let spots = [spot(40.0, 80.0), spot(40.0, 65.0)];
        assert_eq!(places.choose(&spots, (20.0, 10.0), false), Some((1, false)));
    }

    #[test]
    fn a_line_crosses_only_what_it_touches() {
        let area = [10.0, 10.0, 20.0, 20.0];
        assert!(crosses(((0.0, 0.0), (30.0, 30.0)), &area));
        assert!(!crosses(((0.0, 25.0), (30.0, 25.0)), &area));
        assert!(!crosses(((0.0, 0.0), (5.0, 5.0)), &area));
        assert!(crosses(((15.0, 0.0), (15.0, 12.0)), &area));
    }

    #[test]
    fn things_in_a_row_stand_apart_between_the_edges() {
        let mut row = [(10.0, 10.0), (12.0, 10.0), (14.0, 10.0), (95.0, 20.0)];
        assert!(spread(&mut row, (0.0, 100.0)));
        assert_eq!(row.map(|r| r.0), [10.0, 20.0, 30.0, 90.0]);
        assert!(!spread(&mut row, (0.0, 40.0)));
    }

    #[test]
    fn a_name_takes_more_lines_before_it_is_cut() {
        let said = |name: &str, room, most| {
            let (lines, short) = wrapped(name, room, most, wide);
            (lines.join("|"), short)
        };
        assert_eq!(said("Home and contents", 90.0, 3), ("Home and|contents".into(), false));
        assert_eq!(said("Home and contents", 90.0, 1), ("Home and…".into(), true));
        assert_eq!(said("Reconciliation", 60.0, 2), ("Recon…".into(), true));
        assert_eq!(said("", 60.0, 2), (String::new(), false));
    }
}
