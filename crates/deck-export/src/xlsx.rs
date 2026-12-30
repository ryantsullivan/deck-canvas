//! The workbook embedded in each chart, holding the chart's data so "Edit Data" works in
//! PowerPoint. One sheet, `Sheet1`, of text and numbers.

use crate::xml::{DECL, esc};
use crate::zip::Zip;

#[derive(Clone)]
pub enum Cell {
    Text(String),
    Number(f64),
    /// A formula, without its `=`, and the value it gives.
    Formula(String, f64),
    /// A formula that gives words.
    Words(String, String),
    Empty,
}

/// The column letters for a 0-based column: 0 is `A`, 26 is `AA`.
pub fn column(mut index: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(b'A' + (index % 26) as u8);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    name.reverse();
    String::from_utf8(name).unwrap()
}

pub fn workbook(rows: &[Vec<Cell>]) -> anyhow::Result<Vec<u8>> {
    let mut sheet = format!(
        "{DECL}<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>"
    );
    for (r, row) in rows.iter().enumerate() {
        sheet.push_str(&format!("<row r=\"{}\">", r + 1));
        for (c, cell) in row.iter().enumerate() {
            let at = format!("{}{}", column(c), r + 1);
            match cell {
                Cell::Text(text) => sheet.push_str(&format!(
                    "<c r=\"{at}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    esc(text)
                )),
                Cell::Number(n) if n.is_finite() => {
                    sheet.push_str(&format!("<c r=\"{at}\"><v>{n}</v></c>"))
                }
                Cell::Formula(formula, v) if v.is_finite() => {
                    sheet.push_str(&format!("<c r=\"{at}\"><f>{}</f><v>{v}</v></c>", esc(formula)))
                }
                Cell::Words(formula, words) => sheet.push_str(&format!(
                    "<c r=\"{at}\" t=\"str\"><f>{}</f><v>{}</v></c>",
                    esc(formula),
                    esc(words)
                )),
                _ => {}
            }
        }
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData></worksheet>");

    let mut zip = Zip::new();
    zip.add(
        "[Content_Types].xml",
        format!(
            "{DECL}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
<Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
</Types>"
        )
        .as_bytes(),
    )?;
    zip.add(
        "_rels/.rels",
        format!(
            "{DECL}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/>\
</Relationships>"
        )
        .as_bytes(),
    )?;
    zip.add(
        "xl/workbook.xml",
        format!(
            "{DECL}<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
<sheets><sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
        )
        .as_bytes(),
    )?;
    zip.add(
        "xl/_rels/workbook.xml.rels",
        format!(
            "{DECL}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
</Relationships>"
        )
        .as_bytes(),
    )?;
    zip.add("xl/worksheets/sheet1.xml", sheet.as_bytes())?;
    zip.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_letters() {
        assert_eq!(
            [column(0), column(25), column(26), column(51), column(52)],
            ["A", "Z", "AA", "AZ", "BA"]
        );
        assert_eq!(column(701), "ZZ");
        assert_eq!(column(702), "AAA");
    }
}
