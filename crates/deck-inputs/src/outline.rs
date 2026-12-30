//! A document or presentation as text to read, with its tables, charts and pictures set aside under
//! names (`table-1`, `chart-2`) to ask for later.

use crate::sheet::{Cell, Commas, Grid, Sheet};

/// The rows of a table or chart shown in the text; the rest are read by its name.
const SHOWN: (usize, usize) = (30, 20);
/// The most characters of one cell shown in the text.
const CELL: usize = 300;

pub enum Kind {
    Table,
    /// A chart, by its type as the file names it, such as `bar` or `line`.
    Chart(String),
    /// A picture, by its part in the file.
    Picture(String),
}

pub struct Item {
    pub name: String,
    pub kind: Kind,
    /// Its title or description, when it has one.
    pub title: String,
    /// The rows of a table or a chart; empty for a picture.
    pub sheet: Sheet,
}

/// What a file says, in order.
#[derive(Default)]
pub struct Outline {
    /// Markdown, a paragraph, list item, table or whole slide at a time.
    pub blocks: Vec<String>,
    pub items: Vec<Item>,
    /// What a reader should know, as sentences.
    pub notes: Vec<String>,
}

impl Outline {
    fn name(&self, word: &str) -> String {
        let same = |i: &&Item| i.name.starts_with(word);
        format!("{word}-{}", self.items.iter().filter(same).count() + 1)
    }

    pub fn table(&mut self, rows: Vec<Vec<String>>) -> String {
        let name = self.name("table");
        self.keep(name, Kind::Table, String::new(), Sheet::from_rows(rows, Commas::Unknown))
    }

    pub fn chart(&mut self, chart: Chart) -> String {
        let name = self.name("chart");
        self.keep(name, Kind::Chart(chart.kind), chart.title, chart.sheet)
    }

    fn keep(&mut self, name: String, kind: Kind, title: String, sheet: Sheet) -> String {
        let about = match &kind {
            Kind::Chart(kind) => format!(" ({kind} chart)"),
            _ => String::new(),
        };
        let heading = if title.is_empty() { String::new() } else { format!(" {}", line(&title)) };
        let body = match sheet.grid(None, true, SHOWN) {
            Some(grid) => {
                let notes: String = grid.notes.iter().map(|n| format!("\n\n({n})")).collect();
                markdown(&grid) + &notes
            }
            None => "(empty)".into(),
        };
        let text = format!("[{name}]{about}{heading}\n\n{body}");
        self.items.push(Item { name, kind, title, sheet });
        text
    }

    /// The same picture used again keeps its name.
    pub fn picture(&mut self, part: String, title: &str) -> String {
        let same = |i: &&Item| matches!(&i.kind, Kind::Picture(p) if *p == part);
        let name = match self.items.iter().find(same) {
            Some(item) => item.name.clone(),
            None => {
                let name = self.name("picture");
                self.items.push(Item {
                    name: name.clone(),
                    kind: Kind::Picture(part),
                    title: title.into(),
                    sheet: Sheet::default(),
                });
                name
            }
        };
        format!("![{}]({name})", line(title).replace(['[', ']'], ""))
    }
}

/// A chart read from a file.
pub struct Chart {
    pub kind: String,
    pub title: String,
    pub sheet: Sheet,
}

/// Text on one line.
pub fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn markdown(grid: &Grid) -> String {
    let cell = |c: &Option<Cell>| {
        let text = line(&c.as_ref().map(Cell::shown).unwrap_or_default()).replace('|', "\\|");
        match text.char_indices().nth(CELL) {
            Some((at, _)) => format!("{}…", &text[..at]),
            None => text,
        }
    };
    let mut out = Vec::new();
    for (i, row) in grid.rows.iter().enumerate() {
        out.push(format!("| {} |", row.iter().map(cell).collect::<Vec<_>>().join(" | ")));
        if i == 0 {
            out.push(format!("|{}", " --- |".repeat(row.len())));
        }
    }
    if grid.range != grid.whole {
        out.push(format!("(cut: the whole of it is {})", grid.whole));
    }
    out.join("\n")
}

/// Runs of text, each with whether it is bold, as Markdown: `Claims wait **nine days**`. Text that
/// is bold from end to end has nothing to pick out, and is left plain.
pub fn emphasis(runs: &[(String, bool)]) -> String {
    let mut joined: Vec<(String, bool)> = Vec::new();
    for (text, bold) in runs.iter().filter(|r| !r.0.is_empty()) {
        match joined.last_mut() {
            // Space between two bold words is neither.
            Some(last) if last.1 == *bold || text.trim().is_empty() => last.0.push_str(text),
            _ => joined.push((text.clone(), *bold)),
        }
    }
    let some_plain = joined.iter().any(|r| !r.1 && !r.0.trim().is_empty());
    let mut out = String::new();
    for (text, bold) in joined {
        let inner = text.trim();
        if !bold || !some_plain || inner.is_empty() {
            out.push_str(&text);
            continue;
        }
        let start = text.len() - text.trim_start().len();
        let after = &text[start + inner.len()..];
        out.push_str(&format!("{}**{inner}**{after}", &text[..start]));
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bold_words_are_marked_and_bold_lines_are_not() {
        let runs = |r: &[(&str, bool)]| {
            emphasis(&r.iter().map(|(t, b)| (t.to_string(), *b)).collect::<Vec<_>>())
        };
        assert_eq!(
            runs(&[("Wait ", false), ("nine", true), (" days ", true), ("now", false)]),
            "Wait **nine days** now"
        );
        assert_eq!(runs(&[("All ", true), (" ", false), ("bold", true)]), "All  bold");
        assert_eq!(runs(&[("a", false), (" ", true), ("b", false)]), "a b");
    }

    #[test]
    fn items_get_names_in_order_and_long_tables_are_cut() {
        let mut out = Outline::default();
        let rows = (0..40).map(|n| vec![format!("a|{n}"), "12.5%".into()]).collect();
        let text = out.table(rows);
        assert!(text.starts_with("[table-1]\n\n| a\\|0 | 12.5% |\n| --- | --- |\n"), "{text}");
        assert!(text.ends_with("(cut: the whole of it is A1:B40)"));
        assert_eq!(out.picture("p.png".into(), "A [logo]"), "![A logo](picture-1)");
        assert_eq!(out.picture("p.png".into(), "Again"), "![Again](picture-1)");
        assert_eq!(out.table(vec![]), "[table-2]\n\n(empty)");
    }
}
