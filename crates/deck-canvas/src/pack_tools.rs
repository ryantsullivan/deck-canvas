//! The brand pack tools: `read_pack` tells Claude what a pack offers, and `set_pack` puts a deck on
//! another pack, or on the version of its own that is installed now.

use std::path::Path;
use std::sync::Arc;

use canvas_engine::tools::{arg_opt_str, arg_str};
use canvas_engine::{Engine, ToolError, ToolOutput, ToolSpec, doc_key};
use deck_export::pack_draft;
use deck_model::pack::{Pack, named};
use serde_json::{Value, json};

use crate::build::change;
use crate::inputs::load;
use crate::live;
use crate::module::{DeckModule, KIND, deck_path, path_schema};
use crate::packs::{OWN, Packs};
use crate::suggest;

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "read_pack",
            "Read a brand pack: its layouts, each with when to use it and its zones (what kind of text a zone holds, and its size in inches), its color and size tokens, its targets for density, and its rules: words and finishes it does not use, spellings it insists on, and what its reviewers look for. Give a deck's `path` for the pack it is on, once before building slides, or a `pack` by name. With neither, it lists the installed packs.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "pack": { "type": "string", "description": "An installed pack's name." }
                }
            }),
        )
        .read_only(),
        ToolSpec::new(
            "set_pack",
            "Put a deck on another brand pack, or on the installed version of its own. Slides keep their content; returns what no longer has a place, so look those slides over.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "pack": { "type": "string", "description": "An installed pack's name. Left out, the deck stays on its pack and records the version installed now." },
                    "mode": suggest::direct_mode_schema()
                },
                "required": ["path"]
            }),
        ),
        ToolSpec::new(
            "draft_pack",
            "Draft a brand pack from a PowerPoint file, such as a company template or a past deck: its colors, fonts, title style and layouts, and the file without its slides for exports to start from. It goes to `packs/<name>/` in the project, where decks can use it at once. A file shows only part of a brand, so go over `notes`, then edit the pack's files: when to use each layout, the density, and the brand's rules.",
            json!({
                "type": "object",
                "properties": {
                    "file": { "type": "string", "description": "The `.pptx` or `.potx`, relative to the project." },
                    "name": { "type": "string", "description": "The pack's name: lowercase letters, digits and hyphens. No pack may have it yet." },
                    "label": { "type": "string", "description": "The name people see. Defaults to `name`." }
                },
                "required": ["file", "name"]
            }),
        ),
    ]
}

/// A pack as Claude needs it to build slides.
fn pack_outline(pack: &Pack) -> Value {
    let layouts: Vec<Value> = pack
        .layouts
        .iter()
        .map(|l| {
            let zones: serde_json::Map<String, Value> = l
                .zones
                .iter()
                .map(|z| {
                    (z.name.clone(), json!(format!("{}, {} x {} in", z.role, z.rect.w, z.rect.h)))
                })
                .collect();
            json!({ "name": l.name, "use": l.purpose, "zones": zones })
        })
        .collect();
    let (theme, targets) = (&pack.theme, &pack.targets);
    json!({
        "pack": pack.name,
        "label": pack.label,
        "version": pack.version,
        "layouts": layouts,
        "colors": theme.colors().into_iter().collect::<std::collections::BTreeMap<_, _>>(),
        "sizes": theme.sizes.iter().cloned().collect::<std::collections::BTreeMap<_, _>>(),
        "words": targets.words_max,
        "pageWords": targets.page_words,
        "bold": [targets.bold_min, targets.bold_max],
        "titleLines": targets.title_lines,
        "rules": pack.rules,
        "reviewer": pack.reviewer,
    })
}

/// Write the files of a new folder, or none of them. A folder that is there is somebody's.
fn keep(root: &Path, name: &str, files: &[(&str, Vec<u8>)]) -> std::io::Result<()> {
    let packs = root.join(OWN);
    std::fs::create_dir_all(&packs)?;
    if !packs.canonicalize()?.starts_with(root.canonicalize()?) {
        return Err(std::io::Error::other("the folder is a link that leads out of the project"));
    }
    let folder = &packs.join(name);
    std::fs::create_dir(folder)?;
    let written =
        files.iter().try_for_each(|(name, bytes)| std::fs::write(folder.join(name), bytes));
    if written.is_err() {
        let _ = std::fs::remove_dir_all(folder);
    }
    written
}

impl DeckModule {
    pub(crate) async fn pack_call(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Option<Result<ToolOutput, ToolError>> {
        match name {
            "read_pack" => Some(self.read_pack(engine, args).await),
            "set_pack" => Some(self.set_pack(engine, args).await),
            "draft_pack" => Some(self.draft_pack(args).await),
            _ => None,
        }
    }

    async fn read_pack(&self, engine: &Arc<Engine>, args: &Value) -> Result<ToolOutput, ToolError> {
        let packs = self.shelf.fresh();
        let (chosen, moved) = if let Some(name) = arg_opt_str(args, "pack") {
            (packs.pick(name)?, None)
        } else if args.get("path").is_some() {
            let live = engine.docs.open(&doc_key(KIND, &deck_path(args)?)).await?;
            let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
            (packs.of(&files.deck), packs.moved_on(&files.deck))
        } else {
            let list: Vec<Value> = packs
                .all()
                .map(|p| json!({ "pack": p.name, "label": p.label, "version": p.version }))
                .collect();
            return Ok(ToolOutput::json(json!({ "packs": list, "problems": packs.problems })));
        };
        let mut out = pack_outline(&chosen.pack);
        let missing = packs.missing_fonts(&chosen.pack);
        let problems: Vec<String> =
            chosen.problem.into_iter().chain(moved).chain(missing).collect();
        if !problems.is_empty() {
            out["problems"] = json!(problems);
        }
        Ok(ToolOutput::json(out))
    }

    async fn draft_pack(&self, args: &Value) -> Result<ToolOutput, ToolError> {
        let (file, name) = (arg_str(args, "file")?.to_string(), arg_str(args, "name")?.to_string());
        let label = arg_opt_str(args, "label").map(str::trim).filter(|l| !l.is_empty());
        let label = label.unwrap_or(&name).to_string();
        if !named(&name) {
            return Err(ToolError::new(
                "`name` is lowercase letters, digits and hyphens, such as `acme-brand`.",
            ));
        }
        if self.shelf.fresh().has(&name) {
            return Err(ToolError::new(format!(
                "A pack called `{name}` is installed already. Give the draft another name."
            )));
        }
        if self.root().join(OWN).join("pack.json").is_file() {
            return Err(ToolError::new(format!(
                "The project's `{OWN}/` folder is a pack itself. Move its files into a folder of their own inside it first."
            )));
        }
        let folder = format!("{OWN}/{name}");
        let (root, to, called) = (self.root().to_path_buf(), folder.clone(), name.clone());
        let (files, mut notes) = tokio::task::spawn_blocking(move || {
            let bytes = load(&root, &file)?;
            let draft = pack_draft::draft(&bytes, &called, &label)
                .map_err(|why| format!("`{file}` {why}"))?;
            let text = |value: &Value| format!("{value:#}\n").into_bytes();
            let mut files =
                vec![("pack.json", text(&draft.pack)), ("tokens.json", text(&draft.tokens))];
            files.extend(draft.template.map(|bytes| ("template.pptx", bytes)));
            keep(&root, &called, &files)
                .map_err(|e| format!("`{to}` could not be written: {e}"))?;
            let names: Vec<String> = files.iter().map(|(name, _)| format!("{to}/{name}")).collect();
            Ok((names, draft.notes))
        })
        .await
        .map_err(|e| ToolError::new(e.to_string()))?
        .map_err(|why: String| ToolError::new(format!("No pack was made: {why}.")))?;
        // Calls at work, this one too, keep the packs they started with.
        let packs = Packs::read(&self.packs().places);
        let pack = packs.pick(&name)?.pack;
        notes.extend(packs.missing_fonts(&pack));
        let mut out = pack_outline(&pack);
        out["files"] = json!(files);
        out["notes"] = json!(notes);
        Ok(ToolOutput::json(out))
    }

    async fn set_pack(&self, engine: &Arc<Engine>, args: &Value) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let given = arg_opt_str(args, "pack").map(str::to_string);
        let (was, pack) = change(&live, |txn, mut files| {
            let name = given.unwrap_or_else(|| files.deck.pack.name.clone());
            // Recording the version of the pack the deck is on already changes no slide.
            if name != files.deck.pack.name {
                let instead = "Ask the person to let you change the deck directly first.";
                suggest::direct_only(&files, args, "another brand pack", instead)?;
            }
            let pack = self.shelf.fresh().pick(&name)?.pack;
            let was = std::mem::replace(&mut files.deck.pack, pack.reference());
            live::write_deck(txn, &files.deck);
            Ok((was, pack))
        })?;
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        let mut problems = Vec::new();
        for (i, id) in files.deck.slides.iter().enumerate() {
            let Some(slide) = files.slides.get(id) else { continue };
            let scene = self.lay_out_slide(&path, slide, &pack).await;
            problems.extend(scene.notes.into_iter().map(|note| format!("Slide {}: {note}", i + 1)));
        }
        problems.extend(self.packs().missing_fonts(&pack));
        Ok(ToolOutput::json(json!({
            "deck": path,
            "was": was,
            "pack": files.deck.pack,
            "problems": problems,
        })))
    }
}
