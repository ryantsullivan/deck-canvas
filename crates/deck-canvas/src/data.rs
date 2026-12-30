//! Tools around the deck's data and the person's view of it: `set_data` changes a chart's or a
//! table's numbers, `get_selection` reads what the person has selected in the canvas, and
//! `duplicate_deck` copies a deck folder.
//!
//! The canvas page shares its selection through the live document's awareness, as JSON:
//! `{"selection": {"slide": "s-1", "elements": ["e-2"], "quote": "nine days", "at": 1766300000000}}`
//! where `at` is when the person made it, in milliseconds since 1970.

use std::sync::Arc;

use canvas_engine::tools::{arg_opt_str, arg_str};
use canvas_engine::{Engine, ToolError, ToolOutput, ToolSpec, doc_key};
use deck_model::facts::{self, Facts};
use deck_model::layout::{chart_rows, chart_series};
use deck_model::model::ChartData;
use deck_model::{Body, Element};
use serde_json::{Value, json};

use crate::build::change;
use crate::live;
use crate::module::{DeckModule, KIND, deck_path, path_schema, preview, read_csv};
use crate::suggest::{self, Kind, with_version};
use crate::versions::{Target, map_forward};

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "set_data",
            "Change the data of a chart or table, by element id: `rows` inline (for a chart the first row is the header: category, then one column per series; for a table, rows of cell text), or `csv`, a file in the deck folder, for a chart. The chart redraws on the canvas and in every export.",
            with_version(json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "slide": { "description": "The slide's id, number or title.", "type": ["string", "integer"] },
                    "element": { "type": "string" },
                    "rows": { "type": "array", "items": { "type": "array" } },
                    "csv": { "type": "string", "description": "A CSV file inside the deck folder, such as `data/hours.csv`." }
                },
                "required": ["path", "slide", "element"]
            })),
        ),
        ToolSpec::new(
            "get_selection",
            "What the person has selected in the canvas, most recent first across open decks: the slide, the elements with their outline, any quoted words, and the `part` of a diagram by its id in the module. Use it when they say \"this\" or \"these\".",
            json!({ "type": "object", "properties": { "path": path_schema() } }),
        )
        .read_only(),
        ToolSpec::new(
            "duplicate_deck",
            "Copy a deck to a new folder, with its slides and notes but not its comments or suggestions, and give the copy a title. Returns the new deck's outline.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "to": { "type": "string", "description": "The new deck folder, ending in `.deck`." },
                    "title": { "type": "string" }
                },
                "required": ["path", "to"]
            }),
        ),
    ]
}

/// The newest selection a page shares for this deck, with its time.
fn selection(live: &canvas_engine::docs::LiveDoc) -> Option<(u64, Value)> {
    live.awareness()
        .iter()
        .filter_map(|(_, state)| {
            let value: Value = serde_json::from_str(state.data.as_deref()?).ok()?;
            let sel = value.get("selection")?.clone();
            let at = sel.get("at").and_then(Value::as_u64).unwrap_or(0);
            sel.get("slide")?.as_str()?;
            Some((at, sel))
        })
        .max_by_key(|(at, _)| *at)
}

impl DeckModule {
    pub(crate) async fn data_call(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Option<Result<ToolOutput, ToolError>> {
        if !specs().iter().any(|s| s.name == name) {
            return None;
        }
        Some(match name {
            "set_data" => self.set_data(engine, args).await,
            "get_selection" => self.get_selection(engine, args).await,
            _ => self.duplicate_deck(engine, args).await,
        })
    }

    async fn set_data(&self, engine: &Arc<Engine>, args: &Value) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let element_id = arg_str(args, "element")?.to_string();
        let rows = args.get("rows").and_then(Value::as_array).cloned();
        let csv = arg_opt_str(args, "csv").map(str::to_string);
        if rows.is_some() == csv.is_some() {
            return Err(ToolError::new("Give `rows` or `csv`, one of the two."));
        }
        // A CSV is read and checked before the deck changes.
        let mut csv_rows = Vec::new();
        if let Some(csv) = &csv {
            let folder = self.root().join(&path);
            let name = csv.clone();
            let read = tokio::task::spawn_blocking(move || read_csv(&folder, &name))
                .await
                .map_err(|e| ToolError::new(e.to_string()))?
                .map_err(ToolError::new)?;
            chart_series(&read).map_err(|e| ToolError::new(format!("`{csv}`: {e}.")))?;
            csv_rows = read;
        }
        let facts = crate::module::read_facts(&self.root().join(&path));
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let blocked = self.store().suggestions_problem(&path);
        let (id, landed) = change(&live, |txn, mut files| {
            let (id, _) = suggest::target(&files, &path, args.get("slide"))?;
            let route = suggest::route(
                &files,
                files.slides.get(&id),
                Kind::Change,
                args,
                blocked.as_deref(),
            )?;
            let current = suggest::base_slide(&files, &id, &route)
                .ok_or_else(|| ToolError::new(format!("`{path}` has no slide `{id}`.")))?;
            let based_on = arg_opt_str(args, "based_on");
            let t = Target {
                deck: &path,
                current: &current,
                live: files.slides.get(&id),
                made_on: suggest::made_on(&files, &id, &route),
                whole: false,
            };
            let slide = map_forward(&self.seen, t, based_on, |mut slide| {
                let Some(element) = slide.element_mut(&element_id) else {
                    return Err(ToolError::new(format!(
                        "Slide `{id}` has no element `{element_id}`."
                    )));
                };
                set_body_data(
                    element,
                    rows.as_deref(),
                    csv.as_deref().map(|c| (c, csv_rows.as_slice())),
                    &facts,
                )?;
                Ok(slide)
            })?;
            crate::build::check_slide(&slide)?;
            let landed = suggest::land_slide(txn, &mut files, slide, None, &route)?;
            Ok((id, landed))
        })?;
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        Ok(self.landed(&path, files, &id, landed, None).await)
    }

    async fn get_selection(
        &self,
        engine: &Arc<Engine>,
        args: &Value,
    ) -> Result<ToolOutput, ToolError> {
        let only = match args.get("path") {
            Some(_) => Some(doc_key(KIND, &deck_path(args)?)),
            None => None,
        };
        let mut best: Option<(u64, String, Value)> = None;
        for key in engine.docs.keys() {
            if !key.starts_with(&format!("{KIND}:")) || only.as_ref().is_some_and(|o| *o != key) {
                continue;
            }
            let Some(live) = engine.docs.get(&key) else { continue };
            if let Some((at, sel)) = selection(&live)
                && best.as_ref().is_none_or(|(b, _, _)| at > *b)
            {
                best = Some((at, key, sel));
            }
        }
        let Some((_, key, sel)) = best else {
            return Ok(ToolOutput::json(json!({ "selection": null })));
        };
        let path = canvas_engine::split_key(&key).map(|(_, p)| p.to_string()).unwrap_or_default();
        let live = engine.docs.get(&key).ok_or_else(|| ToolError::new("The deck closed."))?;
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        let slide = sel["slide"].as_str().unwrap_or_default().to_string();
        let n = files.deck.slides.iter().position(|s| *s == slide).map(|i| i + 1);
        let elements: Vec<Value> = sel
            .get("elements")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(|e| files.slides.get(&slide)?.element(e).map(preview))
            .collect();
        Ok(ToolOutput::json(json!({
            "deck": path,
            "slide": slide,
            "n": n,
            "elements": elements,
            "quote": sel.get("quote").and_then(Value::as_str),
            "part": sel.get("part").filter(|p| p.is_object()),
        })))
    }

    pub(crate) async fn duplicate_deck(
        &self,
        engine: &Arc<Engine>,
        args: &Value,
    ) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let to = deck_path(&json!({ "path": arg_str(args, "to")? }))?;
        let inside = |a: &str, b: &str| a == b || a.starts_with(&format!("{b}/"));
        // Windows takes `D.deck` and `d.deck` for one folder.
        let folder = |p: &str| if cfg!(windows) { p.to_lowercase() } else { p.to_string() };
        let (from, into) = (folder(&path), folder(&to));
        if inside(&into, &from) || inside(&from, &into) {
            return Err(ToolError::new("`to` must be a new folder outside the deck being copied."));
        }
        if engine.docs.get(&doc_key(KIND, &to)).is_some() {
            return Err(ToolError::new(format!(
                "`{to}` was open in the canvas earlier in this session; pick another folder."
            )));
        }
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let mut files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        files.threads.clear();
        files.stray_threads.clear();
        files.comments = Default::default();
        files.suggestions.clear();
        files.stray_suggestions.clear();
        files.suggestions_meta = Default::default();
        files.deck.review = Default::default();
        if let Some(title) = arg_opt_str(args, "title").map(str::trim).filter(|t| !t.is_empty()) {
            files.deck.title = title.to_string();
        }
        let folder = self.root().join(&to);
        let from = self.root().join(&path);
        let files = crate::store::on_disk(&files);
        let root = self.root().to_path_buf();
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            if folder.exists() {
                anyhow::bail!("`{}` already exists; pick another folder", folder.display());
            }
            // The copy is made beside its destination and moved into place whole, inside the
            // project even when a folder on the way is a link.
            let parent = folder.parent().ok_or_else(|| anyhow::anyhow!("no parent folder"))?;
            let mut existing = parent;
            while !existing.exists() {
                existing = existing.parent().ok_or_else(|| anyhow::anyhow!("no parent folder"))?;
            }
            if !std::fs::canonicalize(existing)?.starts_with(std::fs::canonicalize(&root)?) {
                anyhow::bail!("`{}` is outside the project", folder.display());
            }
            std::fs::create_dir_all(parent)?;
            let name =
                folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let temp = parent.join(format!(".{name}.copying-{:08x}", crate::module::random()));
            let made = copy_deck(&from, &temp, &files).and_then(|()| {
                std::fs::rename(&temp, &folder)?;
                Ok(())
            });
            if made.is_err() {
                let _ = std::fs::remove_dir_all(&temp);
            }
            made
        })
        .await
        .map_err(|e| ToolError::new(e.to_string()))?
        .map_err(|e| ToolError::new(format!("The deck was not copied: {e}")))?;
        let copy = engine.docs.open(&doc_key(KIND, &to)).await?;
        let files = live::snapshot(copy.doc()).map_err(|e| ToolError::new(e.0))?;
        Ok(ToolOutput::json(self.outline(&files, &to, false)))
    }
}

/// Write a deck's files into `to`, then everything else in `from` (chart data, pictures); the
/// deck's comments and suggestions stay behind.
fn copy_deck(
    from: &std::path::Path,
    to: &std::path::Path,
    files: &live::DeckFiles,
) -> anyhow::Result<()> {
    crate::store::write_folder(to, files, None)?;
    const OWN: &[&str] = &[
        "deck.json",
        "slides",
        crate::store::BEFORE,
        crate::store::LARGE,
        "notes",
        "comments.json",
        "suggestions.json",
    ];
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if OWN.iter().any(|o| name == *o) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_dir(&entry.path(), &to.join(&name))?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

/// Put new data on a chart or table element, checked first.
fn set_body_data(
    element: &mut Element,
    rows: Option<&[Value]>,
    csv: Option<(&str, &[Vec<Value>])>,
    facts: &Facts,
) -> Result<(), ToolError> {
    let id = element.id.clone();
    match (&mut element.body, rows, csv) {
        (Body::Chart(chart), Some(rows), None) => {
            let rows: Option<Vec<Vec<Value>>> =
                rows.iter().map(|r| r.as_array().cloned()).collect();
            let rows = rows.ok_or_else(|| {
                ToolError::new(format!("Chart `{id}`: every row is a list of cells."))
            })?;
            // Checked with the facts it cites filled in, and kept as given.
            let mut filled = rows.clone();
            facts::fill_rows(&mut filled, facts);
            chart_rows(chart.chart, &filled)
                .map_err(|e| ToolError::new(format!("Chart `{id}`: {e}.")))?;
            chart.data = ChartData::Rows { rows };
        }
        (Body::Chart(chart), None, Some((csv, rows))) => {
            chart_rows(chart.chart, rows).map_err(|e| ToolError::new(format!("`{csv}`: {e}.")))?;
            chart.data = ChartData::Csv { csv: csv.into() };
        }
        (Body::Table(table), Some(rows), None) => {
            let cells: Option<Vec<Vec<String>>> = rows
                .iter()
                .map(|r| {
                    r.as_array()?
                        .iter()
                        .map(|c| match c {
                            Value::String(s) => Some(s.clone()),
                            Value::Number(n) => Some(n.to_string()),
                            Value::Null => Some(String::new()),
                            _ => None,
                        })
                        .collect()
                })
                .collect();
            let mut cells = cells.ok_or_else(|| {
                ToolError::new(format!("Table `{id}`: every row is a list of cell text."))
            })?;
            let width = cells.iter().map(Vec::len).max().unwrap_or(0);
            if width == 0 {
                return Err(ToolError::new(format!("Table `{id}` needs at least one cell.")));
            }
            // Short rows are padded with empty cells, so every row spans the table.
            for row in &mut cells {
                row.resize(width, String::new());
            }
            table.refill(cells);
        }
        (Body::Table(_), _, Some(_)) => {
            return Err(ToolError::new(format!("Table `{id}` takes `rows`, not a CSV file.")));
        }
        (other, _, _) => {
            return Err(ToolError::new(format!(
                "Element `{id}` is a {}, which has no data; set_data changes charts and tables.",
                other.kind()
            )));
        }
    }
    Ok(())
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_dir(&entry.path(), &to.join(entry.file_name()))?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name()))?;
        }
    }
    Ok(())
}
