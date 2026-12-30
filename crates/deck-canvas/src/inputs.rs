//! Tools for the files a deck is built from: `read_input` reads one, and `bring_input` keeps its
//! rows as a data file, or its picture, in the deck folder, so a chart shows the numbers of the
//! sheet and nobody types them again.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use canvas_engine::tools::{arg_opt_str, arg_str};
use canvas_engine::{Engine, ToolError, ToolOutput, ToolSpec};
use deck_inputs::outline::{Item, Kind, Outline};
use deck_inputs::package::Package;
use deck_inputs::sheet::{Cell, Commas, Grid, Range, Sheet};
use deck_inputs::workbook::{SheetInfo, Workbook, split_sheet};
use deck_inputs::{document, slides, text};
use serde_json::{Value, json};

use crate::media;
use crate::module::{DeckModule, MAX_CSV, deck_path, path_schema};
use crate::raster;

/// The largest file read, in bytes.
const MAX_FILE: u64 = 50 * 1024 * 1024;

/// The rows and columns of a sheet given in one answer, and in the overview of a workbook.
const PAGE: (usize, usize) = (200, 40);
const GLANCE: (usize, usize) = (5, 12);
/// How many sheets an overview looks into.
const GLANCES: usize = 20;
/// The rows and columns kept from a sheet at once.
const KEPT: (usize, usize) = (5000, 100);
/// The characters of a text given in one answer.
const TEXT: usize = 40_000;
/// The characters of one cell given in an answer.
const CELL: usize = 1000;
/// The longest side of a picture shown to Claude, in pixels.
const GLIMPSE: u32 = 1000;

pub fn specs() -> Vec<ToolSpec> {
    let file = json!({ "type": "string", "description": "The file, relative to the project, such as `inputs/budget.xlsx`." });
    let sheet = json!({ "type": "string", "description": "A sheet of a workbook, by name." });
    let range = json!({ "type": "string", "description": "Cells such as `A1:D9`, `'Q1 plan'!B2:E9`, or the name of a range or table in the workbook. Works on a CSV too." });
    let item = json!({ "type": "string", "description": "For a document or a PowerPoint deck: a table, chart or picture in it by name, such as `table-1`." });
    let hidden = json!({ "type": "boolean", "description": "Take in rows and columns the sheet hides. They are left out otherwise, with a note." });
    vec![
        ToolSpec::new(
            "read_input",
            "Read a file the deck is to be built from: a Word document, an Excel workbook, a PowerPoint deck, a CSV, a Markdown or text file, or a picture. A document reads as Markdown and a deck slide by slide with its notes; their tables, charts and pictures have names (`table-1`, `chart-1`, `picture-1`), and `item` reads one of them in full. A workbook answers with its sheets, the first rows of each and its named ranges; ask for a `sheet` or `range` for the rows. Cells read as the sheet shows them (dates, percentages, results of formulas).",
            json!({
                "type": "object",
                "properties": {
                    "file": file,
                    "sheet": sheet,
                    "range": range,
                    "item": item,
                    "hidden": hidden,
                    "from": { "type": "integer", "description": "Where to go on from in a long file, as `next` in the last answer: a line of a text, a slide of a deck, or a paragraph of a document." }
                },
                "required": ["file"]
            }),
        )
        .read_only(),
        ToolSpec::new(
            "bring_input",
            "Keep part of an input file in the deck folder, to use on slides: a range of a workbook or CSV, or a table or chart in a document or PowerPoint deck (`item`), becomes a data file (`data/<name>.csv`) for a chart's `data`, and a picture goes to `assets/`. Use this rather than typing numbers from a sheet into a chart, so they always match it. For a chart, bring a header row, then one row per category. Returns the new file, its header, and a `source` line for the chart.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "file": file,
                    "sheet": sheet,
                    "range": range,
                    "item": item,
                    "hidden": hidden,
                    "name": { "type": "string", "description": "A short name for the new file. Defaults to the names of the file and sheet." }
                },
                "required": ["path", "file"]
            }),
        ),
    ]
}

/// The kinds of file read here.
enum Input {
    Workbook,
    Document,
    Slides,
    Rows,
    Text,
    Picture,
}

fn kind(file: &str) -> Result<Input, String> {
    let extension = file.rsplit_once('.').map_or("", |(_, e)| e).to_lowercase();
    Ok(match extension.as_str() {
        "xlsx" | "xlsm" | "xltx" | "xltm" => Input::Workbook,
        "docx" | "docm" | "dotx" | "dotm" => Input::Document,
        "pptx" | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" => Input::Slides,
        "csv" | "tsv" => Input::Rows,
        "md" | "markdown" | "txt" => Input::Text,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" => Input::Picture,
        "xls" | "xlsb" | "ods" => {
            return Err(format!("`{file}` is not in a format read here; save it as .xlsx"));
        }
        "doc" | "odt" | "rtf" => {
            return Err(format!("`{file}` is not in a format read here; save it as .docx"));
        }
        "ppt" | "odp" => {
            return Err(format!("`{file}` is not in a format read here; save it as .pptx"));
        }
        _ => {
            return Err(format!(
                "`{file}` is not a kind of file read here (.docx, .xlsx, .pptx, .csv, .tsv, .md, .txt or a picture)"
            ));
        }
    })
}

/// Read a file of the project, links followed, but never one outside it.
pub(crate) fn load(root: &Path, file: &str) -> Result<Vec<u8>, String> {
    if !canvas_engine::docs::is_project_path(file) {
        return Err(format!("`{file}` must be a path inside the project"));
    }
    let unread = |e: std::io::Error| format!("`{file}` could not be read: {e}");
    let path = root.join(file).canonicalize().map_err(unread)?;
    if !path.starts_with(root.canonicalize().map_err(unread)?) {
        return Err(format!("`{file}` leads outside the project"));
    }
    let meta = path.metadata().map_err(unread)?;
    if !meta.is_file() {
        return Err(format!("`{file}` is not a file"));
    }
    if meta.len() > MAX_FILE {
        return Err(format!("`{file}` is larger than 50 MB; save the part you need on its own"));
    }
    std::fs::read(&path).map_err(unread)
}

fn words(file: &str, bytes: &[u8]) -> Result<String, String> {
    text::decode(bytes).ok_or_else(|| format!("`{file}` is not text"))
}

/// The file's own name, without its folders.
fn file_name(file: &str) -> &str {
    file.rsplit('/').next().unwrap_or(file)
}

/// What stands between the cells of a CSV. Spreadsheet programs write semicolons where the comma is
/// the decimal sign. Of the two, the one that is on each of the first lines as often is it; when
/// that does not tell, the one there is more of.
fn separator(text: &str) -> char {
    let mut quoted = false;
    let mut lines = vec![[0usize; 2]];
    for c in text.chars() {
        let line = lines.last_mut().expect("one line at least");
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => line[0] += 1,
            ';' if !quoted => line[1] += 1,
            '\n' if !quoted && *line != [0, 0] => {
                if lines.len() == 10 {
                    break;
                }
                lines.push([0, 0]);
            }
            _ => {}
        }
    }
    lines.retain(|l| *l != [0, 0]);
    if lines.is_empty() {
        return ',';
    }
    let even = |n: usize| lines.iter().all(|l| l[n] > 0 && l[n] == lines[0][n]);
    let all = |n: usize| lines.iter().map(|l| l[n]).sum::<usize>();
    let semicolon = match (even(0), even(1)) {
        (true, false) => false,
        // Decimal commas in every row are as even as the semicolons between them.
        (_, true) => true,
        _ => all(1) > 0 && all(1) >= all(0),
    };
    if semicolon { ';' } else { ',' }
}

fn csv_sheet(file: &str, bytes: &[u8]) -> Result<Sheet, String> {
    let text = words(file, bytes)?;
    let separator = match file.to_lowercase().ends_with(".tsv") {
        true => '\t',
        false => separator(&text),
    };
    let rows = deck_model::csv::lines(&text, separator).map_err(|e| format!("`{file}`: {e}"))?;
    let cell = |cell: Value| cell.as_str().unwrap_or_default().to_string();
    let rows = rows.into_iter().map(|r| r.into_iter().map(cell).collect()).collect();
    Ok(Sheet::from_rows(rows, if separator == ',' { Commas::Thousands } else { Commas::Decimal }))
}

/// Which cells of which file a call asks for.
struct Ask {
    file: String,
    sheet: Option<String>,
    range: Option<String>,
    item: Option<String>,
    hidden: bool,
}

impl Ask {
    fn read(args: &Value) -> Result<Ask, ToolError> {
        Ok(Ask {
            file: arg_str(args, "file")?.to_string(),
            sheet: arg_opt_str(args, "sheet").map(str::to_string),
            range: arg_opt_str(args, "range").map(str::to_string),
            item: arg_opt_str(args, "item").map(str::to_string),
            hidden: args.get("hidden").and_then(Value::as_bool).unwrap_or(false),
        })
    }

    fn cells(&self) -> Result<Option<Range>, String> {
        let read = |r: &String| {
            Range::parse(r).ok_or_else(|| {
                format!("`{r}` is not a range of `{}`; write one such as `A1:D9`", self.file)
            })
        };
        self.range.as_ref().map(read).transpose()
    }

    /// The sheet and range of a workbook asked for: by name, by reference, or the only sheet.
    fn find<'b>(&self, book: &'b Workbook) -> Result<(&'b SheetInfo, Option<Range>), String> {
        let file = &self.file;
        let given = self.range.as_deref().map(split_sheet);
        let mut wanted = self.sheet.clone();
        let mut range = None;
        if let Some((in_range, cells)) = given {
            if let (Some(a), Some(b)) = (&in_range, &wanted)
                && !a.eq_ignore_ascii_case(b)
            {
                return Err(format!("`sheet` is `{b}` but `range` is on `{a}`; give one of them"));
            }
            wanted = in_range.or(wanted);
            range = Range::parse(cells);
            if range.is_none() {
                let on = |n: &&deck_inputs::workbook::Named| {
                    n.name.eq_ignore_ascii_case(cells)
                        && wanted.as_ref().is_none_or(|w| n.sheet.eq_ignore_ascii_case(w))
                };
                let found: Vec<_> = book.names.iter().filter(on).collect();
                // A name of the whole workbook goes before one a single sheet has for itself.
                let named = match (found.iter().find(|n| !n.local), found.as_slice()) {
                    (Some(shared), _) => shared,
                    (None, [only]) => only,
                    (None, []) => {
                        return Err(format!(
                            "`{cells}` is neither a range such as `A1:D9` nor a name in `{file}`"
                        ));
                    }
                    (None, several) => {
                        let on: Vec<_> = several.iter().map(|n| format!("`{}`", n.sheet)).collect();
                        return Err(format!(
                            "`{cells}` is a name on several sheets; say which `sheet`: {}",
                            on.join(", ")
                        ));
                    }
                };
                wanted = Some(named.sheet.clone());
                range = Some(named.range);
            }
        }
        let names = || {
            let names: Vec<String> = book.sheets.iter().map(|s| format!("`{}`", s.name)).collect();
            names.join(", ")
        };
        let sheet = match &wanted {
            Some(name) => book
                .sheets
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(name))
                .ok_or_else(|| format!("`{file}` has no sheet `{name}`; it has {}", names()))?,
            None => {
                let mut shown = book.sheets.iter().filter(|s| !s.hidden);
                match (shown.next(), shown.next()) {
                    (Some(only), None) => only,
                    _ => return Err(format!("Say which `sheet` of `{file}`: {}", names())),
                }
            }
        };
        Ok((sheet, range))
    }

    fn empty(&self) -> String {
        let place = self.range.as_ref().or(self.item.as_ref()).or(self.sheet.as_ref());
        match place {
            Some(place) => format!("`{place}` of `{}` is empty", self.file),
            None => format!("`{}` is empty", self.file),
        }
    }
}

/// A cell as Claude reads it: a very long text is cut.
fn glance(cell: &Cell) -> String {
    let text = cell.shown();
    match text.char_indices().nth(CELL) {
        Some((at, _)) => format!("{}… (cut)", &text[..at]),
        None => text,
    }
}

/// Rows as Claude reads them.
fn page(mut grid: Grid) -> Value {
    grid.cut(glance, TEXT);
    let mut out = json!({ "range": grid.range.to_string(), "csv": grid.csv(glance) });
    if grid.range != grid.whole {
        out["cutFrom"] = json!(grid.whole.to_string());
    }
    if !grid.notes.is_empty() {
        out["notes"] = json!(grid.notes);
    }
    out
}

fn read_workbook(ask: &Ask, bytes: &[u8]) -> Result<Value, String> {
    let of_file = |e: String| format!("`{}` {e}", ask.file);
    let book = Workbook::open(bytes).map_err(of_file)?;
    let one = ask.sheet.is_some() || ask.range.is_some();
    if one || book.sheets.iter().filter(|s| !s.hidden).count() == 1 {
        let (info, range) = ask.find(&book)?;
        let sheet = book.sheet(info).map_err(of_file)?;
        let grid = sheet.grid(range, ask.hidden, PAGE).ok_or_else(|| ask.empty())?;
        let mut out = page(grid);
        out["file"] = json!(ask.file);
        out["sheet"] = json!(info.name);
        let others: Vec<&str> =
            book.sheets.iter().filter(|s| s.name != info.name).map(|s| s.name.as_str()).collect();
        if !one && !others.is_empty() {
            out["hiddenSheets"] = json!(others);
        }
        if !one {
            add_names(&mut out, &book);
        }
        return Ok(out);
    }
    let mut sheets = Vec::new();
    for (i, info) in book.sheets.iter().enumerate() {
        let mut out = json!({ "sheet": info.name });
        if info.hidden {
            out["hidden"] = json!(true);
        }
        if i < GLANCES && !info.hidden {
            // One sheet that cannot be read does not hide the others.
            match book.sheet(info).map(|s| s.grid(None, ask.hidden, GLANCE)) {
                Err(e) => out["problem"] = json!(format!("This sheet {e}.")),
                Ok(Some(grid)) => {
                    out["used"] = json!(grid.whole.to_string());
                    out["firstRows"] = json!(grid.csv(glance));
                    if !grid.notes.is_empty() {
                        out["notes"] = json!(grid.notes);
                    }
                }
                Ok(None) => out["empty"] = json!(true),
            }
        }
        sheets.push(out);
    }
    let mut out = json!({ "file": ask.file, "sheets": sheets });
    add_names(&mut out, &book);
    Ok(out)
}

fn add_names(out: &mut Value, book: &Workbook) {
    if !book.names.is_empty() {
        let names = book
            .names
            .iter()
            .map(|n| json!({ "name": n.name, "sheet": n.sheet, "range": n.range.to_string() }));
        out["names"] = names.collect();
    }
}

/// A text from line `from`, as much as one answer holds.
fn read_text(file: &str, text: &str, from: usize) -> Result<Value, String> {
    let lines = text.lines().count();
    let mut out = String::new();
    let mut next = None;
    for (i, line) in text.lines().enumerate().skip(from.max(1) - 1) {
        if !out.is_empty() && out.len() + line.len() > TEXT {
            next = Some(i + 1);
            break;
        }
        match line.char_indices().nth(TEXT) {
            Some((at, _)) => {
                out.push_str(&format!("{}… (the rest of this line is cut)", &line[..at]))
            }
            None => out.push_str(line),
        }
        out.push('\n');
    }
    if out.is_empty() {
        return Err(match lines {
            0 => format!("`{file}` is empty"),
            _ => format!("`{file}` has {lines} lines"),
        });
    }
    let mut out = json!({ "file": file, "text": out });
    if let Some(next) = next {
        out["next"] = json!(next);
        out["lines"] = json!(lines);
    }
    Ok(out)
}

/// A document or a PowerPoint deck, read from its bytes.
fn outline<'b>(ask: &Ask, kind: &Input, bytes: &'b [u8]) -> Result<(Outline, Package<'b>), String> {
    let read = if matches!(kind, Input::Slides) { slides::read } else { document::read };
    read(bytes).map_err(|e| format!("`{}` {e}", ask.file))
}

fn item<'o>(ask: &Ask, outline: &'o Outline, name: &str) -> Result<&'o Item, String> {
    outline.items.iter().find(|i| i.name == name).ok_or_else(|| {
        let names: Vec<String> = outline.items.iter().map(|i| format!("`{}`", i.name)).collect();
        match names.len() {
            0 => format!("`{}` has no tables, charts or pictures", ask.file),
            n => {
                let more = if n > 20 { format!(" and {} more", n - 20) } else { String::new() };
                let some = names[..n.min(20)].join(", ");
                format!("`{}` has no `{name}`; it has {some}{more}", ask.file)
            }
        }
    })
}

/// The file name and bytes of a picture inside an Office file.
fn picture(ask: &Ask, package: &Package, part: &str) -> Result<(String, Vec<u8>), String> {
    let bytes = package.part(part).map_err(|e| format!("`{}` {e}", ask.file))?;
    let bytes = bytes.ok_or_else(|| format!("`{}` has lost its picture `{part}`", ask.file))?;
    Ok((file_name(part).to_string(), bytes))
}

/// The blocks of an outline from number `from`, as much as one answer holds.
fn read_blocks(file: &str, outline: &Outline, from: usize) -> Result<Value, String> {
    let blocks = &outline.blocks;
    let from = from.max(1);
    let mut out = String::new();
    let mut next = None;
    for (i, block) in blocks.iter().enumerate().skip(from - 1) {
        if !out.is_empty() && out.len() + block.len() > TEXT {
            next = Some(i + 1);
            break;
        }
        match block.char_indices().nth(TEXT) {
            Some((at, _)) => out.push_str(&format!("{}… (the rest is cut)", &block[..at])),
            None => out.push_str(block),
        }
        // Items of a list stand together.
        let listed = |b: &String| {
            let mark = b.trim_start().split(' ').next().unwrap_or_default();
            mark == "-" || mark.strip_suffix('.').is_some_and(|n| n.parse::<usize>().is_ok())
        };
        let together = listed(block) && blocks.get(i + 1).is_some_and(listed);
        out.push_str(if together { "\n" } else { "\n\n" });
    }
    if out.is_empty() {
        return Err(match blocks.len() {
            0 => format!("`{file}` has no text"),
            n => format!("`{file}` ends at {n}"),
        });
    }
    let mut answer = json!({ "file": file, "text": out.trim_end() });
    if let Some(next) = next {
        answer["next"] = json!(next);
        answer["of"] = json!(blocks.len());
    }
    if !outline.notes.is_empty() {
        answer["notes"] = json!(outline.notes);
    }
    Ok(answer)
}

/// A picture's size, and a look at it.
fn show(file: &str, name: &str, bytes: &[u8]) -> Result<(Value, Option<Vec<u8>>), String> {
    let (width, height) = media::size(name, bytes)?;
    let answer = json!({ "file": file, "picture": { "width": width, "height": height } });
    Ok((answer, raster::small_png(bytes, GLIMPSE)))
}

/// Read what a call asks for, with a picture of it when it is one.
fn read(root: &Path, ask: &Ask, from: usize) -> Result<(Value, Option<Vec<u8>>), String> {
    let kind = kind(&ask.file)?;
    let bytes = load(root, &ask.file)?;
    if matches!(kind, Input::Picture) {
        return show(&ask.file, &ask.file, &bytes);
    }
    if matches!(kind, Input::Document | Input::Slides) {
        let (outline, package) = outline(ask, &kind, &bytes)?;
        let Some(name) = &ask.item else {
            return Ok((read_blocks(&ask.file, &outline, from)?, None));
        };
        let item = item(ask, &outline, name)?;
        if let Kind::Picture(part) = &item.kind {
            let (name, bytes) = picture(ask, &package, part)?;
            return show(&ask.file, &name, &bytes);
        }
        let grid = item.sheet.grid(ask.cells()?, true, PAGE).ok_or_else(|| ask.empty())?;
        let mut out = page(grid);
        out["file"] = json!(ask.file);
        out["item"] = json!(name);
        if let Kind::Chart(kind) = &item.kind {
            out["chart"] = json!(kind);
        }
        if !item.title.is_empty() {
            out["title"] = json!(item.title);
        }
        return Ok((out, None));
    }
    read_plain(ask, kind, &bytes, from).map(|answer| (answer, None))
}

fn read_plain(ask: &Ask, kind: Input, bytes: &[u8], from: usize) -> Result<Value, String> {
    let file = &ask.file;
    match kind {
        Input::Workbook => read_workbook(ask, bytes),
        Input::Rows => {
            let grid = csv_sheet(file, bytes)?.grid(ask.cells()?, true, PAGE);
            let mut out = page(grid.ok_or_else(|| ask.empty())?);
            out["file"] = json!(file);
            Ok(out)
        }
        Input::Text => read_text(file, &words(file, bytes)?, from),
        // Read before this.
        Input::Document | Input::Slides | Input::Picture => unreachable!("not plain rows or text"),
    }
}

/// Keep rows as a data file of the deck.
fn keep_rows(
    folder: &Path,
    ask: &Ask,
    grid: &Grid,
    name: &str,
    from: &str,
) -> Result<Value, String> {
    if grid.range != grid.whole {
        return Err(format!(
            "`{}` is more than {} rows or {} columns; bring a summary, or a smaller `range`",
            grid.whole, KEPT.0, KEPT.1
        ));
    }
    if grid.rows.first().is_none_or(Vec::is_empty) {
        return Err(format!(
            "`{}` of `{}` is all hidden in the sheet; pass `hidden` to bring it",
            grid.range, ask.file
        ));
    }
    let csv = grid.csv(Cell::data);
    if csv.len() as u64 > MAX_CSV {
        return Err(format!("`{}` of `{}` is larger than 5 MB as data", grid.range, ask.file));
    }
    let path = format!("data/{}.csv", media::plain_name(name, "data"));
    let kept = media::put(folder, &path, csv.as_bytes())?;
    let header: Vec<String> =
        grid.rows[0].iter().map(|c| c.as_ref().map(Cell::shown).unwrap_or_default()).collect();
    let mut notes = grid.notes.clone();
    let (percent, mixed) = grid.percent_columns();
    // A column goes by its header, or by its place when it has none.
    let named = |columns: &[usize]| {
        let name = |c: &usize| match header[*c].as_str() {
            "" => format!("column {}", c + 1),
            name => format!("`{name}`"),
        };
        columns.iter().map(name).collect::<Vec<_>>().join(", ")
    };
    if !percent.is_empty() {
        notes.push(format!(
            "Percentages are kept as 12.5 for 12.5%, so give the chart `units` of `%`: {}.",
            named(&percent)
        ));
    }
    if !mixed.is_empty() {
        notes.push(format!("Some cells here are percentages and some are not: {}.", named(&mixed)));
    }
    let mut out = json!({
        "csv": kept,
        "header": header,
        "rows": grid.rows.len() - 1,
        "source": format!("{}, {from}", file_name(&ask.file)),
    });
    if !notes.is_empty() {
        out["notes"] = json!(notes);
    }
    Ok(out)
}

fn bring(root: &Path, folder: &Path, ask: &Ask, name: Option<String>) -> Result<Value, String> {
    if !folder.join("deck.json").is_file() {
        return Err("There is no such deck; create it with `new_deck` first".into());
    }
    let file = &ask.file;
    let kind = kind(file)?;
    let bytes = load(root, file)?;
    let own = file_name(file);
    let (stem, extension) = own.rsplit_once('.').unwrap_or((own, ""));
    match kind {
        Input::Workbook => {
            let of_file = |e: String| format!("`{file}` {e}");
            let book = Workbook::open(&bytes).map_err(of_file)?;
            let (info, range) = ask.find(&book)?;
            let sheet = book.sheet(info).map_err(of_file)?;
            let grid = sheet.grid(range, ask.hidden, KEPT).ok_or_else(|| ask.empty())?;
            let name = name.unwrap_or_else(|| format!("{stem} {}", info.name));
            let from = format!("{}!{}", info.name, grid.range);
            keep_rows(folder, ask, &grid, &name, &from)
        }
        Input::Rows => {
            let grid = csv_sheet(file, &bytes)?.grid(ask.cells()?, true, KEPT);
            let grid = grid.ok_or_else(|| ask.empty())?;
            let from = grid.range.to_string();
            keep_rows(folder, ask, &grid, name.as_deref().unwrap_or(stem), &from)
        }
        Input::Document | Input::Slides => {
            let (outline, package) = outline(ask, &kind, &bytes)?;
            let wanted = ask.item.as_ref().ok_or_else(|| {
                format!("Say which `item` of `{file}` to bring, as `read_input` names them")
            })?;
            let item = item(ask, &outline, wanted)?;
            let name = name.unwrap_or_else(|| format!("{stem} {wanted}"));
            if let Kind::Picture(part) = &item.kind {
                let (own, bytes) = picture(ask, &package, part)?;
                let extension = own.rsplit_once('.').map_or("", |(_, e)| e);
                return media::save(folder, &format!("{name}.{extension}"), bytes);
            }
            let grid = item.sheet.grid(ask.cells()?, true, KEPT).ok_or_else(|| ask.empty())?;
            let from = match item.title.is_empty() {
                true => wanted.replace('-', " "),
                false => item.title.clone(),
            };
            keep_rows(folder, ask, &grid, &name, &from)
        }
        Input::Text => Err(format!("`{file}` is text; read it with `read_input` and write slides")),
        Input::Picture => {
            let name = name.as_deref().unwrap_or(stem);
            media::save(folder, &format!("{name}.{extension}"), bytes)
        }
    }
}

/// Run file work off the async threads.
async fn off<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, ToolError> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|e| ToolError::new(e.to_string()))?.map_err(|e| ToolError::new(format!("{e}.")))
}

impl DeckModule {
    pub(crate) async fn inputs_call(
        &self,
        _engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Option<Result<ToolOutput, ToolError>> {
        let root: PathBuf = self.root().to_path_buf();
        match name {
            "read_input" => Some(read_input(root, args).await),
            "bring_input" => Some(bring_input(root, args).await),
            _ => None,
        }
    }
}

async fn read_input(root: PathBuf, args: &Value) -> Result<ToolOutput, ToolError> {
    let ask = Ask::read(args)?;
    let from = args.get("from").and_then(Value::as_u64).unwrap_or(1) as usize;
    let (answer, picture) = off(move || read(&root, &ask, from)).await?;
    let out = ToolOutput::json(answer);
    Ok(match picture {
        Some(png) => out.with_png(png),
        None => out,
    })
}

async fn bring_input(root: PathBuf, args: &Value) -> Result<ToolOutput, ToolError> {
    let folder = root.join(deck_path(args)?);
    let ask = Ask::read(args)?;
    let name = arg_opt_str(args, "name").map(str::to_string);
    off(move || bring(&root, &folder, &ask, name)).await.map(ToolOutput::json)
}

#[cfg(test)]
mod tests {
    use super::separator;

    #[test]
    fn the_separator_of_a_csv_is_the_one_its_lines_share() {
        assert_eq!(separator("Quarter;Cost, $k\nQ1;38,5\nQ2;40\n"), ';');
        assert_eq!(separator("Q1;38,5"), ';');
        assert_eq!(separator("38,5;40,2\n39,1;41,0\n"), ';');
        assert_eq!(separator("Site,Note\nLeeds,a; b; c\nYork,d\n"), ',');
        assert_eq!(separator("\"a;b\",c\n\n\"d;e\",f"), ',');
        assert_eq!(separator("one column\nonly"), ',');
    }
}
