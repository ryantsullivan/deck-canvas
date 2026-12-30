//! Tables: column widths from their content, rows as tall as their text, so a short table ends where
//! its rows end. Columns of numbers align right.

use serde::Serialize;

use crate::fit::{self, LINE_HEIGHT, Type};
use crate::layout::{Color, TextStyle, Theme, mix};
use crate::markup::{self, Paragraph};
use crate::model::{Rect, Table};

/// The space inside a cell, left and right, and above and below its text, in inches.
pub const CELL_X: f64 = 0.08;
pub const CELL_Y: f64 = 0.06;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableScene {
    /// Column widths in inches.
    pub columns: Vec<f64>,
    pub rows: Vec<TableRow>,
    pub style: TextStyle,
    /// How each column aligns: `left`, `center` or `right`.
    pub aligns: Vec<String>,
    /// The rule under the header, and the lighter one between rows.
    pub rule: Color,
    pub line: Color,
    /// The height its place gives it; taller rows run past it.
    pub room: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TableRow {
    pub height: f64,
    pub header: bool,
    /// One entry per column; a short row has empty cells at its end.
    pub cells: Vec<Vec<Paragraph>>,
}

impl TableScene {
    /// Whether a word is wider than its column, and so broken between characters.
    pub fn breaks_words(&self) -> bool {
        self.rows.iter().enumerate().any(|(r, row)| {
            row.cells.iter().enumerate().any(|(c, cell)| {
                let set = self.cell_style(r, c);
                let room = self.columns[c] - 2.0 * CELL_X;
                fit::breaks_words(cell, room, set.set())
            })
        })
    }

    pub fn height(&self) -> f64 {
        self.rows.iter().map(|r| r.height).sum()
    }

    /// The box of each cell in the table at `at`, row by row, inside its padding.
    pub fn cells(&self, at: &Rect) -> Vec<(usize, usize, Rect)> {
        let mut out = Vec::new();
        let mut y = at.y;
        for (r, row) in self.rows.iter().enumerate() {
            let mut x = at.x;
            for (c, w) in self.columns.iter().enumerate() {
                let rect = Rect {
                    x: x + CELL_X,
                    y: y + CELL_Y,
                    w: (w - 2.0 * CELL_X).max(0.0),
                    h: (row.height - 2.0 * CELL_Y).max(0.0),
                };
                out.push((r, c, rect));
                x += w;
            }
            y += row.height;
        }
        out
    }

    /// The text style of a cell.
    pub fn cell_style(&self, row: usize, column: usize) -> TextStyle {
        let header = self.rows[row].header;
        TextStyle {
            bold: self.style.bold || header,
            align: self.aligns[column].clone(),
            // A header sits on its rule; other cells start level.
            anchor: if header { "bottom" } else { "top" }.into(),
            ..self.style.clone()
        }
    }
}

/// Whether a cell reads as a number: `1,250`, `$3.4m`, `(12%)`, `+5 pts`. Empty and dash cells
/// say nothing either way.
fn numeric(text: &str) -> Option<bool> {
    let text = text.trim();
    if text.is_empty() || matches!(text, "-" | "\u{2013}" | "\u{2014}" | "n/a") {
        return None;
    }
    let digits = text.chars().filter(char::is_ascii_digit).count();
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    let starts = text
        .trim_start_matches([
            '(', '+', '-', '\u{2212}', '~', '<', '>', '$', '\u{a3}', '\u{20ac}', ' ',
        ])
        .starts_with(|c: char| c.is_ascii_digit() || c == '.');
    Some(starts && digits > 0 && letters <= 3)
}

/// Lay out a table in the width of `rect`.
pub fn lay_out(
    table: &Table,
    rect: &Rect,
    style: TextStyle,
    line: Option<Color>,
    theme: &Theme,
) -> TableScene {
    let n = table.rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let cells: Vec<Vec<Vec<Paragraph>>> = table
        .rows
        .iter()
        .map(|row| {
            (0..n).map(|c| row.get(c).map(|t| markup::parse(t)).unwrap_or_default()).collect()
        })
        .collect();
    let bold = |r: usize| style.bold || (table.header && r == 0);

    let columns = match table.widths.as_deref().and_then(|w| shares(w, n)) {
        Some(shares) => shares.into_iter().map(|s| s * rect.w).collect(),
        None => widths(&cells, n, rect.w, style.set(), &bold),
    };
    let line_h = style.size * LINE_HEIGHT / 72.0;
    let rows = cells
        .into_iter()
        .enumerate()
        .map(|(r, cells)| {
            let text_h = cells
                .iter()
                .zip(&columns)
                .map(|(cell, w)| {
                    fit::wrap(cell, (w - 2.0 * CELL_X).max(0.0), style.set().or_bold(bold(r)))
                        .height
                })
                .fold(line_h, f64::max);
            TableRow { height: text_h + 2.0 * CELL_Y, header: table.header && r == 0, cells }
        })
        .collect::<Vec<_>>();
    // A column of numbers aligns right unless the table says how to align.
    let body = if table.header { 1 } else { 0 };
    let aligns = (0..n)
        .map(|c| {
            let mut seen =
                table.rows.iter().skip(body).filter_map(|row| {
                    numeric(&markup::plain(row.get(c).map_or("", |c| c.as_str())))
                });
            let numbers = c > 0 && seen.next().is_some_and(|first| first && seen.all(|x| x));
            if style.align == "left" && numbers { "right".into() } else { style.align.clone() }
        })
        .collect();
    let rule = line.unwrap_or_else(|| theme.structure.clone());
    let light = mix(&rule, &theme.background, 0.75);
    TableScene { columns, rows, style, aligns, rule, line: light, room: rect.h }
}

/// Given widths as shares of the table that add up to one; none when they cannot be used.
fn shares(widths: &[f64], n: usize) -> Option<Vec<f64>> {
    let total: f64 = widths.iter().sum();
    (widths.len() == n && widths.iter().all(|w| *w > 0.0) && total.is_finite())
        .then(|| widths.iter().map(|w| w / total).collect())
}

/// Column widths from content: each column gets the room its longest line wants when they all fit,
/// and otherwise at least its longest word, with the rest shared by what each still wants.
fn widths(
    rows: &[Vec<Vec<Paragraph>>],
    n: usize,
    room: f64,
    set: Type<'_>,
    bold: &impl Fn(usize) -> bool,
) -> Vec<f64> {
    let mut least = vec![0.0f64; n];
    let mut most = vec![0.0f64; n];
    for (r, row) in rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            for p in cell {
                let indent = fit::indent(p.bullet, set.size);
                let whole: f64 = p
                    .runs
                    .iter()
                    .map(|x| fit::width(&x.text, set.or_bold(bold(r) || x.bold)))
                    .sum();
                most[c] = most[c].max(indent + whole);
                for word in fit::joined(&p.runs) {
                    let w: f64 = word
                        .iter()
                        .map(|x| fit::width(x.text.trim_end(), set.or_bold(bold(r) || x.bold)))
                        .sum();
                    least[c] = least[c].max(indent + w);
                }
            }
        }
    }
    // A hair over the measured width, so rounding never breaks a line that fits.
    let pad = 2.0 * CELL_X + 0.02;
    least.iter_mut().chain(&mut most).for_each(|w| *w += pad);
    let (least_all, most_all): (f64, f64) = (least.iter().sum(), most.iter().sum());
    if most_all <= room {
        // Everything fits on one line: share what is left, so the table fills its place.
        let extra = (room - most_all) / n as f64;
        most.iter().map(|w| w + extra).collect()
    } else if least_all <= room {
        let k = (room - least_all) / (most_all - least_all);
        least.iter().zip(&most).map(|(l, m)| l + (m - l) * k).collect()
    } else {
        least.iter().map(|w| w / least_all * room).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::role_style;

    fn table(rows: &[&[&str]]) -> TableScene {
        let table = Table {
            rows: rows.iter().map(|r| r.iter().map(|c| (*c).into()).collect()).collect(),
            header: true,
            widths: None,
        };
        let theme = Theme::neutral();
        let style = TextStyle { size: 12.0, ..role_style(&theme, "body") };
        lay_out(&table, &Rect { x: 1.0, y: 1.0, w: 8.0, h: 3.0 }, style, None, &theme)
    }

    #[test]
    fn columns_take_their_width_from_content_and_fill_the_table() {
        let t = table(&[
            &["Step", "What happens", "Hours"],
            &[
                "Intake",
                "The form is read and checked for the documents a claim needs before it is given to an adjuster",
                "1,250",
            ],
            &["Payment", "Same day", "90"],
        ]);
        assert!((t.columns.iter().sum::<f64>() - 8.0).abs() < 1e-9);
        assert!(t.columns[1] > 2.0 * t.columns[0], "{:?}", t.columns);
        assert_eq!(t.aligns, ["left", "left", "right"]);
        assert!(t.rows[0].header && !t.rows[1].header);
        // The long cell takes two lines, the others one; the table ends where its rows end.
        assert!(t.rows[1].height > t.rows[2].height);
        assert!(t.height() < 1.5);
        assert_eq!(t.cells(&Rect { x: 1.0, y: 1.0, w: 8.0, h: 3.0 }).len(), 9);
    }

    #[test]
    fn numbers_are_told_from_words() {
        for n in ["1,250", "$3.4m", "(12%)", "+5 pts", "0.4x", "-3"] {
            assert_eq!(numeric(n), Some(true), "{n}");
        }
        for w in ["Intake", "2027 plan year", "Q2", "3 of the 5 teams"] {
            assert_eq!(numeric(w), Some(false), "{w}");
        }
        assert_eq!(numeric(" - "), None);
    }

    #[test]
    fn a_short_row_and_bad_widths_still_lay_out() {
        let t = table(&[&["A", "B", "C"], &["1"]]);
        assert_eq!(t.rows[1].cells.len(), 3);
        assert_eq!(shares(&[1.0, 3.0], 2), Some(vec![0.25, 0.75]));
        assert_eq!(shares(&[1.0], 2), None);
        assert_eq!(shares(&[1.0, -1.0], 2), None);
    }

    #[test]
    fn a_word_in_two_weights_keeps_its_column_wide_enough() {
        let long =
            "The form is read and checked for the documents a claim needs before it goes on ";
        let t = table(&[&["Step", "Cost"], &[&long.repeat(6), "$**1,900,000,000**,"]]);
        let cell = &t.rows[1].cells[1];
        assert_eq!(fit::wrap(cell, t.columns[1] - 2.0 * CELL_X, t.style.set()).lines.len(), 1);
    }
}
