//! A small CSV reader for chart data files: commas, double-quoted fields with `""` for a quote,
//! and CRLF or LF line ends. Cells stay text; the chart reads numbers out of them.

use serde_json::Value;

/// Rows of text cells. A blank line ends no row; trailing blank lines are dropped.
pub fn parse(text: &str) -> Result<Vec<Vec<Value>>, String> {
    let mut rows = lines(text, ',')?;
    rows.retain(|row| !(row.len() == 1 && row[0] == ""));
    Ok(rows)
}

/// The same with any character between cells, such as a tab, and with blank lines kept as rows of
/// one empty cell, so a row's place is its place in the file.
pub fn lines(text: &str, separator: char) -> Result<Vec<Vec<Value>>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row: Vec<Value> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut at_start = true;
    let mut chars = text.chars().peekable();
    let mut line = 1;
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => quoted = false,
                '\n' => {
                    line += 1;
                    cell.push(c);
                }
                _ => cell.push(c),
            }
            continue;
        }
        match c {
            '"' if at_start => {
                quoted = true;
                at_start = false;
            }
            c if c == separator => {
                row.push(Value::String(std::mem::take(&mut cell)));
                at_start = true;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' => {
                row.push(Value::String(std::mem::take(&mut cell)));
                rows.push(std::mem::take(&mut row));
                at_start = true;
                line += 1;
            }
            _ => {
                cell.push(c);
                at_start = false;
            }
        }
    }
    if quoted {
        return Err(format!("a quoted cell that starts by line {line} is never closed"));
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(Value::String(cell));
        rows.push(row);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn quoted_cells_commas_and_line_ends() {
        let rows =
            parse("\u{feff}Quarter,\"Hours, saved\"\r\nQ1,\"1,200\"\n\nQ2,\"say \"\"hi\"\"\"\n")
                .unwrap();
        assert_eq!(
            rows,
            vec![
                vec![json!("Quarter"), json!("Hours, saved")],
                vec![json!("Q1"), json!("1,200")],
                vec![json!("Q2"), json!("say \"hi\"")],
            ]
        );
        assert_eq!(parse("a,b").unwrap(), vec![vec![json!("a"), json!("b")]]);
        assert_eq!(
            lines("a,b\tc\n\nd", '\t').unwrap(),
            vec![vec![json!("a,b"), json!("c")], vec![json!("")], vec![json!("d")]]
        );
        assert!(parse("a,\"b\nc").unwrap_err().contains("never closed"));
    }
}
