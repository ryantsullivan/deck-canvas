//! Excel workbooks: the sheets, their cells as they are shown, and the names given to ranges.

use std::collections::BTreeMap;

use roxmltree::Node;

use crate::format::{self, Look};
use crate::package::{Package, all, attr, child, is, on, parse};
use crate::sheet::{Cell, MAX_COLUMNS, MAX_ROWS, Range, Sheet, cell_at};

pub struct SheetInfo {
    pub name: String,
    pub hidden: bool,
    part: String,
}

/// A name someone gave to a range: a defined name, or a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub sheet: String,
    pub range: Range,
    /// Whether it belongs to its sheet alone, so another sheet may use it too.
    pub local: bool,
}

pub struct Workbook<'a> {
    package: Package<'a>,
    pub sheets: Vec<SheetInfo>,
    pub names: Vec<Named>,
    strings: Vec<String>,
    looks: Vec<Look>,
    from_1904: bool,
}

/// The text of a shared or inline string: its runs, without the reading aids of East Asian text.
fn string(node: Node) -> String {
    let mut out = String::new();
    for part in node.children() {
        if is(part, "t") {
            out.push_str(part.text().unwrap_or_default());
        } else if is(part, "r") {
            out.push_str(child(part, "t").and_then(|t| t.text()).unwrap_or_default());
        }
    }
    unescape(&out)
}

/// Characters XML cannot hold are written `_x000D_` in a workbook.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("_x") {
        out.push_str(&rest[..at]);
        let code = rest.get(at + 2..at + 6).filter(|_| rest.as_bytes().get(at + 6) == Some(&b'_'));
        match code.and_then(|c| u32::from_str_radix(c, 16).ok()).and_then(char::from_u32) {
            Some(c) => {
                if c != '\r' {
                    out.push(c);
                }
                rest = &rest[at + 7..];
            }
            None => {
                out.push_str("_x");
                rest = &rest[at + 2..];
            }
        }
    }
    out + rest
}

/// A stored number to the fifteen digits spreadsheets show, so 0.1 + 0.2 reads as 0.3.
fn tidy(n: f64) -> f64 {
    format!("{n:.14e}").parse().unwrap_or(n)
}

/// A stored number as the cell its format makes of it.
pub fn numbered(n: f64, look: Look, from_1904: bool) -> Cell {
    match look {
        Look::Plain => Cell::Number(tidy(n)),
        Look::Percent => Cell::Percent(tidy(n * 100.0)),
        Look::Scaled(times) => Cell::Scaled(tidy(n / 1000f64.powi(times.into())), times),
        Look::Elapsed { unit, seconds } => {
            let (shown, count) = format::elapsed(n, unit, seconds);
            Cell::Elapsed { shown, count: tidy(count), unit }
        }
        look => format::date(n, look, from_1904).map_or(Cell::Number(tidy(n)), Cell::Text),
    }
}

/// Split `'Q1 plan'!$B$2:$E$9` into its sheet and its range.
pub fn split_sheet(text: &str) -> (Option<String>, &str) {
    let Some((sheet, range)) = text.rsplit_once('!') else { return (None, text) };
    let bare = sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\''));
    (Some(bare.map_or(sheet.to_string(), |s| s.replace("''", "'"))), range)
}

impl<'a> Workbook<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, String> {
        let package = Package::open(bytes)?;
        let main = package.main_part()?;
        let rels = package.rels(&main)?;
        let text = package.xml(&main)?;
        let doc = parse(&text)?;
        let root = doc.root_element();
        if !is(root, "workbook") {
            return Err("is not an Excel workbook".into());
        }
        let sheets: Vec<SheetInfo> = all(root, "sheet")
            .filter_map(|s| {
                let rel = rels.get(attr(s, "id")?)?;
                // Sheets that hold only a chart have no cells.
                (rel.kind == "worksheet").then_some(())?;
                Some(SheetInfo {
                    name: s.attribute("name")?.to_string(),
                    hidden: s.attribute("state").is_some_and(|s| s != "visible"),
                    part: rel.part.clone()?,
                })
            })
            .collect();
        let names = all(root, "definedName")
            .filter(|n| !on(n.attribute("hidden")))
            .filter_map(|n| {
                let name = n.attribute("name").filter(|n| !n.starts_with("_xlnm."))?;
                let (sheet, range) = split_sheet(n.text()?);
                let sheet = sheets.iter().find(|s| Some(&s.name) == sheet.as_ref())?;
                let range = Range::parse(range)?;
                let local = n.attribute("localSheetId").is_some();
                Some(Named { name: name.to_string(), sheet: sheet.name.clone(), range, local })
            })
            .collect();
        let from_1904 = on(child(root, "workbookPr").and_then(|p| p.attribute("date1904")));
        let part = |kind: &str| rels.values().find(|r| r.kind == kind).and_then(|r| r.part.clone());
        let mut strings = Vec::new();
        if let Some(text) = part("sharedStrings").map(|p| package.xml(&p)).transpose()? {
            let doc = parse(&text)?;
            strings = doc.root_element().children().filter(|n| is(*n, "si")).map(string).collect();
        }
        let mut looks = Vec::new();
        if let Some(text) = part("styles").map(|p| package.xml(&p)).transpose()? {
            looks = read_looks(parse(&text)?.root_element());
        }
        let mut book = Workbook { package, sheets, names, strings, looks, from_1904 };
        book.add_tables()?;
        Ok(book)
    }

    /// Tables are ranges with a name of their own.
    fn add_tables(&mut self) -> Result<(), String> {
        for sheet in &self.sheets {
            let mut rels: Vec<_> = self.package.rels(&sheet.part)?.into_iter().collect();
            rels.sort_by(|a, b| a.0.cmp(&b.0));
            for part in rels.into_iter().filter(|r| r.1.kind == "table").filter_map(|r| r.1.part) {
                let text = self.package.xml(&part)?;
                let doc = parse(&text)?;
                let table = doc.root_element();
                let name = table.attribute("displayName").or(table.attribute("name"));
                let range = table.attribute("ref").and_then(Range::parse);
                if let (Some(name), Some(range)) = (name, range) {
                    let (name, sheet) = (name.to_string(), sheet.name.clone());
                    self.names.push(Named { name, sheet, range, local: false });
                }
            }
        }
        Ok(())
    }

    /// Read a sheet's cells.
    pub fn sheet(&self, info: &SheetInfo) -> Result<Sheet, String> {
        let text = self.package.xml(&info.part)?;
        let doc = parse(&text)?;
        let root = doc.root_element();
        let mut out = Sheet::default();
        for column in all(root, "col").filter(|c| on(c.attribute("hidden"))) {
            let side = |name: &str| column.attribute(name)?.parse::<usize>().ok();
            if let (Some(min @ 1..), Some(max)) = (side("min"), side("max")) {
                out.hidden_columns.extend(min - 1..max.min(MAX_COLUMNS));
            }
        }
        out.merged = all(root, "mergeCell").filter_map(|m| Range::parse(attr(m, "ref")?)).collect();
        // Rows and cells may leave out where they are, and then follow the one before.
        let mut next_row = 0;
        for row in child(root, "sheetData").into_iter().flat_map(|d| d.children()) {
            if !is(row, "row") {
                continue;
            }
            let given = row.attribute("r").and_then(|r| r.parse::<usize>().ok()?.checked_sub(1));
            let r = given.unwrap_or(next_row);
            if r >= MAX_ROWS {
                return Err("is damaged: a row is past the end of the sheet".into());
            }
            next_row = r + 1;
            if on(row.attribute("hidden")) {
                out.hidden_rows.insert(r);
            }
            let mut next_column = 0;
            for cell in row.children().filter(|c| is(*c, "c")) {
                let at = cell.attribute("r").and_then(cell_at).unwrap_or((r, next_column));
                if at.1 >= MAX_COLUMNS {
                    return Err("is damaged: a cell is past the end of the sheet".into());
                }
                next_column = at.1 + 1;
                if let Some(value) = self.cell(cell) {
                    out.cells.insert(at, value);
                }
            }
        }
        Ok(out)
    }

    fn cell(&self, cell: Node) -> Option<Cell> {
        let value = child(cell, "v").and_then(|v| v.text()).filter(|v| !v.is_empty());
        let text = |t: String| (!t.is_empty()).then_some(Cell::Text(t));
        let kind = cell.attribute("t").unwrap_or("n");
        if kind == "inlineStr" {
            return text(string(child(cell, "is")?));
        }
        let Some(value) = value else {
            // A formula that gives an empty text has a result; one never worked out has none.
            return (child(cell, "f").is_some() && kind != "str").then_some(Cell::Unsaved);
        };
        match kind {
            "s" => text(self.strings.get(value.trim().parse::<usize>().ok()?)?.clone()),
            "str" => text(unescape(value)),
            "b" => text(if on(Some(value.trim())) { "TRUE" } else { "FALSE" }.into()),
            "e" => Some(Cell::Error(value.to_string())),
            "d" => text(value.trim_end_matches("T00:00:00").replace('T', " ")),
            _ => {
                let n: f64 = value.trim().parse().ok().filter(|n: &f64| n.is_finite())?;
                let style = cell.attribute("s").and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                let look = self.looks.get(style).copied().unwrap_or_default();
                Some(numbered(n, look, self.from_1904))
            }
        }
    }
}

/// What each cell style says its numbers are.
fn read_looks(root: Node) -> Vec<Look> {
    let custom: BTreeMap<u32, Look> = child(root, "numFmts")
        .into_iter()
        .flat_map(|f| f.children())
        .filter_map(|f| {
            let id = f.attribute("numFmtId")?.parse().ok()?;
            Some((id, format::read(f.attribute("formatCode")?)))
        })
        .collect();
    child(root, "cellXfs")
        .into_iter()
        .flat_map(|x| x.children())
        .filter(|x| is(*x, "xf"))
        .map(|x| {
            let id = x.attribute("numFmtId").and_then(|i| i.parse().ok()).unwrap_or(0);
            custom.get(&id).copied().unwrap_or_else(|| format::built_in(id))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use deck_export::zip::Zip;

    const ALL: (usize, usize) = (100, 100);

    /// A workbook as Excel writes it, with only the parts a reader needs.
    fn file(parts: &[(&str, &str)]) -> Vec<u8> {
        let rel = |id: &str, kind: &str, target: &str| {
            format!(r#"<Relationship Id="{id}" Type="http://x.example/{kind}" Target="{target}"/>"#)
        };
        let mut zip = Zip::new();
        let top = rel("rId1", "officeDocument", "xl/workbook.xml");
        zip.add("_rels/.rels", format!("<Relationships>{top}</Relationships>").as_bytes()).unwrap();
        let book = rel("rId1", "worksheet", "worksheets/sheet1.xml")
            + &rel("rId2", "worksheet", "/xl/worksheets/sheet2.xml")
            + &rel("rId3", "sharedStrings", "sharedStrings.xml")
            + &rel("rId4", "styles", "styles.xml");
        let book = format!("<Relationships>{book}</Relationships>");
        zip.add("xl/_rels/workbook.xml.rels", book.as_bytes()).unwrap();
        for (name, body) in parts {
            zip.add(name, body.as_bytes()).unwrap();
        }
        zip.finish().unwrap()
    }

    const BOOK: &str = r#"<workbook xmlns:r="r"><sheets>
<sheet name="Q1 plan" r:id="rId1"/><sheet name="Notes" state="hidden" r:id="rId2"/></sheets>
<definedNames><definedName name="hours">'Q1 plan'!$A$1:$B$3</definedName>
<definedName name="_xlnm.Print_Area">'Q1 plan'!$A$1</definedName>
<definedName name="gone">#REF!</definedName></definedNames></workbook>"#;
    const STYLES: &str = r#"<styleSheet><numFmts><numFmt numFmtId="164" formatCode="mmm\-yy"/><numFmt numFmtId="165" formatCode="0,,"/></numFmts>
<cellStyleXfs><xf numFmtId="9"/></cellStyleXfs>
<cellXfs><xf numFmtId="0"/><xf numFmtId="10"/><xf numFmtId="164"/><xf numFmtId="165"/><xf numFmtId="46"/></cellXfs></styleSheet>"#;
    const STRINGS: &str = r#"<sst><si><t>Month</t></si>
<si><r><t xml:space="preserve">Hours </t></r><r><t>saved</t></r><rPh><t>x</t></rPh></si></sst>"#;

    #[test]
    fn cells_read_as_they_are_shown() {
        let sheet = r#"<worksheet><cols><col min="6" max="7" hidden="1"/></cols><sheetData>
<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="inlineStr"><is><t>Share</t></is></c></row>
<row><c s="2"><v>46112</v></c><c><v>0.30000000000000004</v></c><c s="1"><v>0.125</v></c><c><f>B2*2</f></c><c t="e"><f>1/0</f><v>#DIV/0!</v></c></row>
<row r="3"><c r="B3" s="3"><v>12000000</v></c><c r="C3" s="4"><v>1.5</v></c></row>
<row r="4" hidden="1"><c r="B4"><v>1900</v></c><c r="C4" t="b"><v>1</v></c><c r="D4" t="str"><f>""</f><v></v></c></row>
</sheetData><mergeCells><mergeCell ref="A1:A2"/></mergeCells></worksheet>"#;
        let bytes = file(&[
            ("xl/workbook.xml", BOOK),
            ("xl/worksheets/sheet1.xml", sheet),
            ("xl/worksheets/sheet2.xml", "<worksheet><sheetData/></worksheet>"),
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                r#"<Relationships><Relationship Id="rId1" Type="http://x.example/table" Target="../tables/table1.xml"/></Relationships>"#,
            ),
            ("xl/tables/table1.xml", r#"<table name="T" displayName="Shares" ref="A1:C2"/>"#),
            ("xl/styles.xml", STYLES),
            ("xl/sharedStrings.xml", STRINGS),
        ]);
        let book = Workbook::open(&bytes).unwrap();
        let seen: Vec<_> = book.sheets.iter().map(|s| (s.name.as_str(), s.hidden)).collect();
        assert_eq!(seen, [("Q1 plan", false), ("Notes", true)]);
        let names: Vec<_> =
            book.names.iter().map(|n| (n.name.as_str(), n.range.to_string())).collect();
        assert_eq!(names, [("hours", "A1:B3".to_string()), ("Shares", "A1:C2".to_string())]);

        let sheet = book.sheet(&book.sheets[0]).unwrap();
        let grid = sheet.grid(None, false, ALL).unwrap();
        assert_eq!(grid.range.to_string(), "A1:E4");
        assert_eq!(
            grid.csv(Cell::shown),
            "Month,Hours saved,Share,,\nMar 2026,0.3,12.5%,,#DIV/0!\n,12,36:00:00,,\n"
        );
        assert_eq!(grid.csv(Cell::data).lines().nth(1), Some("Mar 2026,0.3,12.5,,"));
        assert_eq!(grid.percent_columns(), (vec![2], vec![]));
        assert_eq!(grid.csv(Cell::data).lines().nth(2), Some(",12,36,,"));
        assert_eq!(grid.notes.len(), 6, "{:?}", grid.notes);
        assert!(grid.notes[3].contains("in millions, as they are here: B3."));
        assert!(grid.notes[4].contains("36 for 36:00:00"));
        assert!(grid.notes[1].contains("blank: D2."));
        assert!(grid.notes[2].contains("E2 (#DIV/0!)"));
        let all = sheet.grid(None, true, ALL).unwrap();
        assert_eq!(all.csv(Cell::shown).lines().last(), Some(",1900,TRUE,,"));
        let far = file(&[
            ("xl/workbook.xml", BOOK),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><sheetData><row r="18446744073709551615"/><row><c><v>1</v></c></row></sheetData></worksheet>"#,
            ),
            ("xl/styles.xml", STYLES),
            ("xl/sharedStrings.xml", STRINGS),
        ]);
        let far = Workbook::open(&far).unwrap();
        assert!(far.sheet(&far.sheets[0]).unwrap_err().contains("past the end"));
        assert!(book.sheet(&book.sheets[1]).unwrap().grid(None, false, ALL).is_none());
    }

    #[test]
    fn small_things_in_text() {
        assert_eq!(unescape("a_x000D_\nb _x1 _xé00D_"), "a\nb _x1 _xé00D_");
        assert_eq!(split_sheet("'Ann''s plan'!A1:B2"), (Some("Ann's plan".into()), "A1:B2"));
        assert_eq!(split_sheet("Plan!A1"), (Some("Plan".into()), "A1"));
        assert_eq!(split_sheet("A1"), (None, "A1"));
        assert_eq!(tidy(1.1 * 3.0), 3.3);
    }
}
