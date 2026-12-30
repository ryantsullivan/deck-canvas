//! A sheet of cells, wherever it came from, and the rows of a range of it.

use std::collections::{BTreeMap, BTreeSet};

use crate::format::Unit;

/// The size of the largest sheet a spreadsheet program makes.
pub const MAX_ROWS: usize = 1_048_576;
pub const MAX_COLUMNS: usize = 16_384;

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Text(String),
    Number(f64),
    /// A number shown as a percentage, already times a hundred: 12.5 for 12.5%.
    Percent(f64),
    /// A number shown in thousands (1), millions (2) and so on, already divided.
    Scaled(f64, u8),
    /// A length of time, as shown and as a count of its unit: `36:30` is 36.5 hours.
    Elapsed {
        shown: String,
        count: f64,
        unit: Unit,
    },
    /// What a formula gave instead of a value, such as `#N/A`.
    Error(String),
    /// A formula whose result was never saved in the file.
    Unsaved,
}

impl Cell {
    /// The cell as someone reads it.
    pub fn shown(&self) -> String {
        match self {
            Cell::Text(t) | Cell::Error(t) => t.clone(),
            Cell::Number(n) | Cell::Scaled(n, _) => n.to_string(),
            Cell::Elapsed { shown, .. } => shown.clone(),
            Cell::Percent(n) => format!("{n}%"),
            Cell::Unsaved => String::new(),
        }
    }

    /// The cell as a chart's data file holds it: numbers bare, and nothing where there is no value.
    pub fn data(&self) -> String {
        match self {
            Cell::Percent(n) | Cell::Elapsed { count: n, .. } => n.to_string(),
            Cell::Error(_) => String::new(),
            other => other.shown(),
        }
    }
}

/// A block of cells, 0-based, with its last row and column in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub top: usize,
    pub left: usize,
    pub bottom: usize,
    pub right: usize,
}

/// The letters of a 0-based column.
pub fn column(mut index: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(char::from(b'A' + (index % 26) as u8));
        if index < 26 {
            return name.iter().rev().collect();
        }
        index = index / 26 - 1;
    }
}

/// A reference such as `B7`, `$B$7`, `B` or `7`, as its 0-based row and column.
fn reference(text: &str) -> Option<(Option<usize>, Option<usize>)> {
    let text = text.replace('$', "");
    let split = text.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(text.len());
    let (letters, digits) = text.split_at(split);
    if letters.len() > 3 || digits.len() > 7 || text.is_empty() {
        return None;
    }
    let column = letters
        .bytes()
        .fold(0, |n, b| n * 26 + usize::from(b.to_ascii_uppercase() - b'A') + 1)
        .checked_sub(1);
    let row = match digits {
        "" => None,
        digits if digits.bytes().all(|b| b.is_ascii_digit()) => {
            Some(digits.parse::<usize>().ok()?.checked_sub(1)?)
        }
        _ => return None,
    };
    let fits = row.is_none_or(|r| r < MAX_ROWS) && column.is_none_or(|c| c < MAX_COLUMNS);
    fits.then_some((row, column))
}

/// The 0-based row and column of one cell, such as `B7`.
pub fn cell_at(text: &str) -> Option<(usize, usize)> {
    let (row, column) = reference(text)?;
    Some((row?, column?))
}

impl Range {
    /// Read `B2:E9`, `B2`, whole columns `B:D` or whole rows `2:5`.
    pub fn parse(text: &str) -> Option<Range> {
        let text = text.trim();
        let (from, to) = match text.split_once(':') {
            Some((from, to)) => (reference(from)?, reference(to)?),
            None => {
                let at = cell_at(text)?;
                let at = (Some(at.0), Some(at.1));
                (at, at)
            }
        };
        let side = |a: Option<usize>, b: Option<usize>, last: usize| match (a, b) {
            (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
            (None, None) => Some((0, last)),
            _ => None,
        };
        let (top, bottom) = side(from.0, to.0, MAX_ROWS - 1)?;
        let (left, right) = side(from.1, to.1, MAX_COLUMNS - 1)?;
        Some(Range { top, left, bottom, right })
    }

    fn holds(&self, (row, column): (usize, usize)) -> bool {
        (self.top..=self.bottom).contains(&row) && (self.left..=self.right).contains(&column)
    }

    /// The part both ranges cover.
    pub fn within(&self, other: &Range) -> Option<Range> {
        let r = Range {
            top: self.top.max(other.top),
            left: self.left.max(other.left),
            bottom: self.bottom.min(other.bottom),
            right: self.right.min(other.right),
        };
        (r.top <= r.bottom && r.left <= r.right).then_some(r)
    }
}

impl std::fmt::Display for Range {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}{}", column(self.left), self.top + 1)?;
        if (self.top, self.left) != (self.bottom, self.right) {
            write!(f, ":{}{}", column(self.right), self.bottom + 1)?;
        }
        Ok(())
    }
}

/// What the comma in a number of a text file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Commas {
    /// Between thousands: the comma already separates the cells.
    Thousands,
    /// Likely the decimal sign, since something else separates the cells.
    Decimal,
    /// Either, as in a table of a document.
    Unknown,
}

#[derive(Clone, Debug, Default)]
pub struct Sheet {
    /// By row, then column. Empty cells are not here.
    pub cells: BTreeMap<(usize, usize), Cell>,
    pub hidden_rows: BTreeSet<usize>,
    pub hidden_columns: BTreeSet<usize>,
    pub merged: Vec<Range>,
    /// What a reader should know about the whole sheet, as sentences.
    pub notes: Vec<String>,
}

/// The rows of a range, as wide as the range, with what a reader should know about them.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// What the rows cover, and what was asked for: more when it was cut to size.
    pub range: Range,
    pub whole: Range,
    pub rows: Vec<Vec<Option<Cell>>>,
    /// Where each row is in the sheet, 0-based.
    pub numbers: Vec<usize>,
    /// Sentences, such as which cells hold a formula with no saved result.
    pub notes: Vec<String>,
}

/// A number written with a decimal comma and points between thousands, and whether it can be
/// nothing else: `1240,5` can not, while `1,240` and `1.240` may be thousands in another style.
fn comma_number(text: &str) -> Option<(f64, bool)> {
    let text = text.trim();
    let text = text.strip_suffix('%').map_or(text, str::trim_end);
    let bare = text.trim_start_matches(['+', '-']);
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let (whole, rest) = match bare.split_once(',') {
        Some((whole, rest)) => (whole, Some(rest)),
        None => (bare, None),
    };
    let mut groups = whole.split('.');
    let first = groups.next().filter(|g| digits(g))?;
    // A code such as `01067` is not a number.
    if first.len() > 1 && first.starts_with('0') {
        return None;
    }
    let mut grouped = false;
    for group in groups {
        grouped = true;
        // `0.125` has no thousands to set apart.
        (first != "0").then_some(())?;
        (digits(group) && group.len() == 3 && first.len() <= 3).then_some(())?;
    }
    if rest.is_some_and(|r| !digits(r)) || text.len() - bare.len() > 1 {
        return None;
    }
    let n = text.replace('.', "").replace(',', ".").parse().ok()?;
    let sure =
        rest.is_some_and(|r| r.len() != 3 || grouped || first.len() > 3 || first.starts_with('0'));
    Some((n, sure))
}

/// Whether a number can only have a decimal point: `1.25`, `12.5%`, `1,240.50` or `1,234,567`.
fn point_number(text: &str) -> bool {
    let bare = text.strip_suffix('%').map_or(text, str::trim_end);
    let whole = bare.split('.').next().unwrap_or_default().trim_start_matches(['+', '-']);
    let mut groups = whole.split(',');
    let first = groups.next().unwrap_or_default();
    let mut grouped = 0;
    let thousands = groups.all(|g| {
        grouped += 1;
        g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit())
    });
    let fits = thousands && (grouped == 0 || (1..=3).contains(&first.len()));
    let sure = grouped > 1 || bare.contains('.');
    fits && sure && comma_number(text).is_none() && bare.replace(',', "").parse::<f64>().is_ok()
}

/// The first few of a list of cells, as a phrase.
fn cells_named(cells: &[String]) -> String {
    match cells.len() {
        0..=5 => cells.join(", "),
        n => format!("{} and {} more", cells[..5].join(", "), n - 5),
    }
}

impl Sheet {
    /// A sheet of text cells, as a CSV holds them. A share such as `12.5%` is read as one, and so
    /// are numbers with a decimal comma, in a file whose separator shows that it uses them.
    pub fn from_rows(rows: Vec<Vec<String>>, style: Commas) -> Sheet {
        let every = || rows.iter().flatten().map(|t| t.trim());
        // `1.25` can only have a decimal point, which settles how the whole file writes them.
        let points = every().any(point_number);
        let sure = every().any(|t| comma_number(t).is_some_and(|c| c.1));
        let either =
            |sign: char| every().any(|t| t.contains(sign) && comma_number(t).is_some_and(|c| !c.1));
        // In a document, `1,240` beside `3,4` says that a comma is not always the decimal sign.
        let (commas, unclear) = match style {
            Commas::Thousands => (false, false),
            Commas::Decimal if sure && !points => (true, false),
            Commas::Decimal => (false, sure || either(',') || (either('.') && !points)),
            Commas::Unknown => {
                let mixed = points || either(',');
                let grouped = either('.') && !points && !sure;
                (sure && !mixed, (sure && mixed) || grouped)
            }
        };
        let mut out = Sheet::default();
        for (r, row) in rows.into_iter().enumerate() {
            for (c, text) in row.into_iter().enumerate().filter(|(_, t)| !t.is_empty()) {
                let (number, percent) = match text.trim().strip_suffix('%') {
                    Some(number) => (number.trim_end(), true),
                    None => (text.trim(), false),
                };
                let number = match commas {
                    true => comma_number(number).map(|n| n.0),
                    false if percent => number.parse().ok().filter(|n: &f64| n.is_finite()),
                    false => None,
                };
                let cell = match (number, percent) {
                    (Some(n), true) => Cell::Percent(n),
                    (Some(n), false) => Cell::Number(n),
                    (None, _) => Cell::Text(text),
                };
                out.cells.insert((r, c), cell);
            }
        }
        if unclear {
            out.notes.push(
                "Numbers such as `1,240` or `1.240` here may be thousands or decimals. They were \
kept as written; a chart reads the comma as thousands and the point as decimals."
                    .into(),
            );
        }
        if commas {
            out.notes
                .push("Numbers here have a decimal comma: `1.240,5` was read as 1240.5.".into());
        }
        out
    }

    /// The smallest range that holds every cell with something in it.
    pub fn used(&self) -> Option<Range> {
        let (top, bottom) = (self.cells.keys().next()?.0, self.cells.keys().next_back()?.0);
        let left = self.cells.keys().map(|k| k.1).min()?;
        let right = self.cells.keys().map(|k| k.1).max()?;
        Some(Range { top, left, bottom, right })
    }

    /// The rows of `range`, cut to the cells in use and to `most` rows and columns. Rows and
    /// columns hidden in the sheet are left out unless `hidden`, and either way a note says so.
    pub fn grid(&self, range: Option<Range>, hidden: bool, most: (usize, usize)) -> Option<Grid> {
        let used = self.used()?;
        let whole = range.map_or(Some(used), |r| r.within(&used))?;
        let keep = |out: &BTreeSet<usize>, n: &usize| hidden || !out.contains(n);
        // One more than fits says whether anything was cut.
        let columns = (whole.left..=whole.right).filter(|c| keep(&self.hidden_columns, c));
        let mut columns: Vec<usize> = columns.take(most.1 + 1).collect();
        let shown = (whole.top..=whole.bottom).filter(|r| keep(&self.hidden_rows, r));
        let mut shown: Vec<usize> = shown.take(most.0 + 1).collect();
        let mut range = whole;
        if shown.len() > most.0 {
            shown.truncate(most.0);
            range.bottom = *shown.last()?;
        }
        if columns.len() > most.1 {
            columns.truncate(most.1);
            range.right = *columns.last()?;
        }
        let row = |r: &usize| columns.iter().map(|c| self.cells.get(&(*r, *c)).cloned()).collect();
        Some(Grid {
            range,
            whole,
            rows: shown.iter().map(row).collect(),
            numbers: shown,
            notes: self.notes(&range, hidden),
        })
    }

    fn notes(&self, range: &Range, hidden: bool) -> Vec<String> {
        let mut notes = self.notes.clone();
        let left = if hidden { "and shown here" } else { "and left out" };
        let rows = self.hidden_rows.range(range.top..=range.bottom).map(|r| (r + 1).to_string());
        let columns = self.hidden_columns.range(range.left..=range.right).map(|c| column(*c));
        for (what, names) in
            [("Rows", rows.collect::<Vec<_>>()), ("Columns", columns.collect::<Vec<_>>())]
        {
            if !names.is_empty() {
                notes.push(format!("{what} hidden in the sheet {left}: {}.", cells_named(&names)));
            }
        }
        let mut unsaved = Vec::new();
        let mut errors = Vec::new();
        let mut scaled: BTreeMap<u8, Vec<String>> = BTreeMap::new();
        let mut lengths = Vec::new();
        let mut length = None;
        for (at, cell) in self.cells.range((range.top, 0)..(range.bottom + 1, 0)) {
            let shows = hidden
                || !(self.hidden_rows.contains(&at.0) || self.hidden_columns.contains(&at.1));
            if range.holds(*at) && shows {
                let name = format!("{}{}", column(at.1), at.0 + 1);
                match cell {
                    Cell::Unsaved => unsaved.push(name),
                    Cell::Error(e) => errors.push(format!("{name} ({e})")),
                    Cell::Scaled(_, times) => scaled.entry(*times).or_default().push(name),
                    Cell::Elapsed { shown, count, unit } => {
                        lengths.push(name);
                        length.get_or_insert((shown, count, unit));
                    }
                    _ => {}
                }
            }
        }
        if !unsaved.is_empty() {
            notes.push(format!(
                "The file holds no result for these formulas, so their cells are blank: {}. \
Open the workbook in a spreadsheet program and save it to get them.",
                cells_named(&unsaved)
            ));
        }
        if !errors.is_empty() {
            notes.push(format!("These formulas give an error: {}.", cells_named(&errors)));
        }
        for (times, names) in &scaled {
            let scale = ["thousands", "millions", "billions", "trillions"]
                [usize::from(*times).clamp(1, 4) - 1];
            notes.push(format!(
                "The sheet shows these numbers in {scale}, as they are here: {}.",
                cells_named(names)
            ));
        }
        if let Some((shown, count, unit)) = length {
            notes.push(format!(
                "Lengths of time go into a chart's data as a count of {}, {count} for {shown}: {}.",
                unit.name(),
                cells_named(&lengths)
            ));
        }
        let merged: Vec<String> = self
            .merged
            .iter()
            .filter(|m| m.within(range).is_some())
            .map(ToString::to_string)
            .collect();
        if !merged.is_empty() {
            notes.push(format!(
                "Merged cells have their value in the first cell and blanks after it: {}.",
                cells_named(&merged)
            ));
        }
        notes
    }
}

impl Grid {
    /// Leave out rows past about `most` characters, keeping one, and say where the rows then end.
    pub fn cut(&mut self, write: fn(&Cell) -> String, most: usize) {
        let mut size = 0;
        let fits = |row: &&Vec<Option<Cell>>| {
            size += row.iter().map(|c| 1 + c.as_ref().map_or(0, |c| write(c).len())).sum::<usize>();
            size <= most
        };
        let fits = self.rows.iter().take_while(fits).count().max(1);
        if fits < self.rows.len() {
            self.rows.truncate(fits);
            self.range.bottom = self.numbers[fits - 1];
        }
    }

    /// The rows as CSV, each cell written by `write`.
    pub fn csv(&self, write: fn(&Cell) -> String) -> String {
        let mut out = String::new();
        for row in &self.rows {
            for (i, cell) in row.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let text = cell.as_ref().map(write).unwrap_or_default();
                let quote = text.contains([',', '"', '\n', '\r']) || text.trim() != text;
                match quote {
                    true => out.push_str(&format!("\"{}\"", text.replace('"', "\"\""))),
                    false => out.push_str(&text),
                }
            }
            out.push('\n');
        }
        out
    }

    /// Which columns under the first row are percentages, by position; and which of them also hold
    /// plain numbers, which then sit on another scale.
    pub fn percent_columns(&self) -> (Vec<usize>, Vec<usize>) {
        let wide = self.rows.first().map_or(0, Vec::len);
        let has = |c: usize, test: fn(&Cell) -> bool| {
            self.rows.iter().skip(1).any(|r| r[c].as_ref().is_some_and(test))
        };
        let percent = (0..wide).filter(|c| has(*c, |v| matches!(v, Cell::Percent(_))));
        let percent: Vec<usize> = percent.collect();
        let mixed = percent.iter().copied().filter(|c| has(*c, |v| matches!(v, Cell::Number(_))));
        (percent.clone(), mixed.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_read_and_write_the_way_spreadsheets_do() {
        for text in ["B2:E9", "A1", "AA10:AB12", "XFD1048576"] {
            assert_eq!(Range::parse(text).unwrap().to_string(), text);
        }
        assert_eq!(Range::parse("$e$9:b2").unwrap().to_string(), "B2:E9");
        assert_eq!(Range::parse("B:C").unwrap().to_string(), "B1:C1048576");
        assert_eq!(Range::parse("2:3").unwrap().to_string(), "A2:XFD3");
        for wrong in ["", "B", "7", "A0", "XFE1", "B2:C", "A1:B2:C3", "Q1 total", "É1"] {
            assert_eq!(Range::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_grid_is_cut_to_what_is_there_and_leaves_out_what_is_hidden() {
        let row = |cells: &[&str]| cells.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        let mut sheet = Sheet::from_rows(
            vec![
                row(&["Quarter", "Hours, saved"]),
                row(&["Q1", " 1,200"]),
                row(&["Q2", "say \"hi\""]),
            ],
            Commas::Thousands,
        );
        let all = sheet.grid(Range::parse("A:Z"), false, (10, 10)).unwrap();
        assert_eq!(all.range.to_string(), "A1:B3");
        assert_eq!(
            all.csv(Cell::shown),
            "Quarter,\"Hours, saved\"\nQ1,\" 1,200\"\nQ2,\"say \"\"hi\"\"\"\n"
        );
        assert!(sheet.grid(Range::parse("D4:E5"), false, (10, 10)).is_none());

        sheet.hidden_rows.insert(1);
        let cut = sheet.grid(None, false, (10, 10)).unwrap();
        assert_eq!(cut.rows.len(), 2);
        assert_eq!(cut.notes, ["Rows hidden in the sheet and left out: 2."]);
        assert_eq!(sheet.grid(None, true, (10, 10)).unwrap().rows.len(), 3);

        // One stray cell far away does not make a sheet too big to read.
        sheet.cells.insert((MAX_ROWS - 1, MAX_COLUMNS - 1), Cell::Number(1.0));
        let part = sheet.grid(None, false, (2, 1)).unwrap();
        assert_eq!((part.range.to_string(), part.rows.len()), ("A1:A3".into(), 2));
        assert_eq!(part.whole.to_string(), "A1:XFD1048576");
    }

    #[test]
    fn a_range_that_just_fits_is_whole_whatever_is_hidden_after_it() {
        let rows = (0..3).map(|n| vec![n.to_string(), "x".into()]).collect();
        let mut sheet = Sheet::from_rows(rows, Commas::Thousands);
        sheet.hidden_rows.insert(2);
        sheet.hidden_columns.insert(1);
        let grid = sheet.grid(None, false, (2, 1)).unwrap();
        assert_eq!((grid.range, grid.rows.len()), (grid.whole, 2));
        assert_ne!(sheet.grid(None, true, (2, 2)).unwrap().range, grid.whole);
    }

    #[test]
    fn shares_and_decimal_commas_in_text_are_numbers() {
        let read = |cells: &[&str], commas: Commas| {
            let sheet =
                Sheet::from_rows(vec![cells.iter().map(|c| c.to_string()).collect()], commas);
            let grid = sheet.grid(None, false, (1, 9)).unwrap();
            (grid.csv(Cell::data), grid.notes.len())
        };
        assert_eq!(
            read(&["Q1", "12.5%", "n/a %", "1,200"], Commas::Thousands).0,
            "Q1,12.5,n/a %,\"1,200\"\n"
        );
        let (rows, notes) =
            read(&["1240,5", "1.240", "-3,25%", "2026", "1.2.3", "Q1"], Commas::Decimal);
        assert_eq!((rows.as_str(), notes), ("1240.5,1240,-3.25,2026,1.2.3,Q1\n", 1));
        assert_eq!(read(&["0,125", "1,250"], Commas::Decimal).0, "0.125,1.25\n");
        assert_eq!(read(&["01067", "2,5"], Commas::Decimal).0, "01067,2.5\n");
        assert_eq!(read(&["Q1", "1.250"], Commas::Decimal), ("Q1,1.250\n".into(), 1));
        assert_eq!(read(&["1.25", "1.250"], Commas::Decimal), ("1.25,1.250\n".into(), 0));
        let (rows, notes) = read(&["3,4", "1.250", "0.125"], Commas::Decimal);
        assert_eq!((rows.as_str(), notes), ("\"3,4\",1.250,0.125\n", 1));
        // In a document, one pair of steps does not turn thousands into decimals.
        let (rows, notes) = read(&["3,4", "1,240"], Commas::Unknown);
        assert_eq!((rows.as_str(), notes), ("\"3,4\",\"1,240\"\n", 1));
        assert_eq!(read(&["38,5", "1.250,75"], Commas::Unknown).0, "38.5,1250.75\n");
        assert_eq!(read(&["1.240", "2.500"], Commas::Unknown), ("1.240,2.500\n".into(), 1));
        assert_eq!(read(&["1,240", "2,250"], Commas::Unknown).1, 0);
        for point in ["12.5%", "1,240.50", "1,234,567"] {
            let (rows, notes) = read(&["1,2", point], Commas::Unknown);
            assert!(rows.starts_with("\"1,2\","), "{rows}");
            assert_eq!(notes, 1);
        }
        // Nothing here says which style it is, so it stays as it was written.
        assert_eq!(read(&["1,240", "Q1"], Commas::Decimal), ("\"1,240\",Q1\n".into(), 1));
    }
}
