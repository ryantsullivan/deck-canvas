//! `export`: the deck as a `.pptx`, a vector PDF or one offline HTML file, one slide as a PNG or
//! the notes as a talk track, written to the project's git-ignored `build/` folder. Skipped slides drop out. Check runs first: its errors and open placeholders
//! come back as warnings, and anything that must not leave this machine (the link token, a local
//! path, a key) stops the export.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use canvas_engine::axum::http::{StatusCode, header};
use canvas_engine::axum::response::{IntoResponse, Response};
use canvas_engine::tools::arg_opt_str;
use canvas_engine::{Engine, ToolError, ToolOutput, ToolSpec, doc_key};
use deck_export::media::{Media, Picture};
use deck_export::pptx::{self, SlideOut};
use deck_export::pptx_template::Template;
use deck_export::script::{self, ScriptSlide};
use deck_export::{html, svg};
use deck_model::check::{self, Finding, Level, Secret};
use deck_model::layout::{ItemKind, PAGE_H, PAGE_W, Scene, Theme};
use deck_model::model::Rect;
use deck_model::pack::Pack;
use deck_model::picture::Kind;
use deck_model::refit::refit;
use deck_model::relayout;
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};

use crate::blocks;
use crate::build::slide_id;
use crate::live;
use crate::media::{For, media, pictures};
use crate::module::{DeckModule, KIND, deck_path, path_schema};

/// How many slides are made ready at once. Canvases that do not answer for their embeds are waited
/// on together, so an export is not held up by each in turn.
const AT_ONCE: usize = 4;

pub fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec::new(
        "export",
        "Export the deck to the project's git-ignored `build/` folder: `pptx` (native text, charts with their data, shapes and notes), `pdf` (vector, fonts embedded, drawn like the canvas), `html` (one file that presents offline, with transitions and a presenter view with notes) `png` (one slide) or `script` (the speaker notes as a talk track to rehearse with, in Markdown, with times). Skipped slides are left out. Check runs first and its errors and placeholders come back as warnings; a link token, local path or key in the deck stops the export. Returns the file's path.",
        json!({
            "type": "object",
            "properties": {
                "path": path_schema(),
                "format": { "type": "string", "enum": ["pptx", "pdf", "html", "png", "script"] },
                "slide": {
                    "description": "For `png`: the slide's id, number or title. Defaults to the first shown slide.",
                    "type": ["string", "integer"]
                },
                "fonts": {
                    "type": "string",
                    "enum": ["pack", "standard"],
                    "description": "For `pptx`: the pack's fonts (default), or fonts every PowerPoint has, with the text of every slide fitted again, for people without the pack's fonts installed."
                }
            },
            "required": ["path", "format"]
        }),
    )]
}

/// Where an export of `deck` (a project path ending in `.deck`) goes: `build/<deck path>.<ext>`,
/// with the slide id in `ext` for a picture of one slide.
pub fn out_path(root: &Path, deck: &str, ext: &str) -> PathBuf {
    let stem = deck.strip_suffix(".deck").unwrap_or(deck);
    root.join("build").join(format!("{stem}.{ext}"))
}

/// Write an export, keeping `build/` out of git with an ignore file of its own.
fn write_out(root: &Path, file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let ignore = root.join("build/.gitignore");
    if !ignore.exists() {
        canvas_engine::docs::write_atomic(&ignore, b"*\n")?;
    }
    canvas_engine::docs::write_atomic(file, bytes)
}

/// Fonts every copy of PowerPoint has, for decks sent to people without the pack's fonts.
fn standard_fonts(theme: &Theme) -> Theme {
    Theme { heading_font: "Arial".into(), body_font: "Arial".into(), ..theme.clone() }
}

/// The pictures that hold a secret in their text, as a sentence each.
fn picture_leaks(media: &Media, secrets: &[Secret]) -> Vec<String> {
    let mut out: Vec<String> = media
        .pictures
        .iter()
        .filter_map(|(src, picture)| {
            // The other kinds have had their metadata taken out.
            let Picture::File { kind: Kind::Svg | Kind::Gif, bytes, .. } = picture else {
                return None;
            };
            let why = check::leak(&String::from_utf8_lossy(bytes), secrets)?;
            Some(format!("The picture `{src}` holds {why}; take it out before exporting."))
        })
        .collect();
    out.sort();
    out
}

impl DeckModule {
    /// The canvas tokens and the project's folders, as given and as resolved.
    fn secrets(&self, engine: &Engine) -> Vec<Secret> {
        let mut out = vec![Secret::Token(engine.token().to_string())];
        let public = engine.public_page().1;
        if public != engine.token() {
            out.push(Secret::Token(public));
        }
        let given = self.root().to_path_buf();
        for root in [std::fs::canonicalize(&given).ok(), std::path::absolute(&given).ok()]
            .into_iter()
            .flatten()
        {
            // The root of a disk is in every path, and says nothing.
            if root.parent().is_none() {
                continue;
            }
            // Windows starts a real path with `\\?\`, which nobody writes, and takes both slashes.
            let given = root.display().to_string();
            let given = match given.strip_prefix(r"\\?\UNC\") {
                Some(share) => format!(r"\\{share}"),
                None => given.strip_prefix(r"\\?\").unwrap_or(&given).to_string(),
            };
            for root in [crate::slashed(Path::new(&given)), given] {
                if !out.contains(&Secret::Path(root.clone())) {
                    out.push(Secret::Path(root));
                }
            }
        }
        out
    }

    pub(crate) async fn export_call(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Option<Result<ToolOutput, ToolError>> {
        if name != "export" {
            return None;
        }
        Some(self.export(engine, args).await)
    }

    /// `POST /api/deck/export`, with what the tool takes: the file, for the person to keep. The
    /// first line of the answer is what the tool says, as JSON, and the file is the rest. `seen` is
    /// what the page has of the deck, and all of it is in the file.
    pub(crate) async fn export_for_page(&self, engine: &Arc<Engine>, ask: &Value) -> Response {
        let made = async {
            let seen = BASE64
                .decode(arg_opt_str(ask, "seen").unwrap_or(""))
                .map_err(|_| ToolError::new("`seen` is not base64."))?;
            engine.docs.open(&doc_key(KIND, &deck_path(ask)?)).await?.arrive(&seen).await?;
            self.make(engine, ask).await
        };
        match made.await {
            Ok((said, bytes)) => {
                let mut body = format!("{said}\n").into_bytes();
                body.extend(bytes);
                // Only ever a download: a page in it would otherwise run beside the canvas.
                let headers = [
                    (header::CONTENT_TYPE, "application/octet-stream"),
                    (header::CONTENT_DISPOSITION, "attachment"),
                    (header::CACHE_CONTROL, "no-store"),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                ];
                (headers, body).into_response()
            }
            Err(e) => (StatusCode::CONFLICT, e.0).into_response(),
        }
    }

    async fn export(&self, engine: &Arc<Engine>, args: &Value) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::json(self.make(engine, args).await?.0))
    }

    /// Write the file. Returns what to say of it, and what is in it.
    async fn make(
        &self,
        engine: &Arc<Engine>,
        args: &Value,
    ) -> Result<(Value, Vec<u8>), ToolError> {
        let path = deck_path(args)?;
        let format = arg_opt_str(args, "format").unwrap_or("");
        if !["pptx", "pdf", "html", "png", "script"].contains(&format) {
            return Err(ToolError::new("`format` is `pptx`, `pdf`, `html`, `png` or `script`."));
        }
        let fonts = arg_opt_str(args, "fonts").unwrap_or("pack");
        if !["pack", "standard"].contains(&fonts) {
            return Err(ToolError::new("`fonts` is `pack` or `standard`."));
        }
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let mut files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        // Titles and notes leave with their numbers in, like the slides.
        let given = files.clone();
        let facts = crate::module::read_facts(&self.root().join(&path));
        for slide in files.slides.values_mut() {
            if let std::borrow::Cow::Owned(filled) = deck_model::facts::fill(slide, &facts) {
                *slide = filled;
            }
        }
        for notes in files.notes.values_mut() {
            *notes = deck_model::facts::say(notes, &facts);
        }
        let shown: Vec<String> = match format {
            "png" => vec![match args.get("slide") {
                Some(asked) => slide_id(&given, &path, Some(asked))?,
                None => files
                    .deck
                    .slides
                    .iter()
                    .find(|id| !files.deck.skipped.contains(id))
                    .cloned()
                    .ok_or_else(|| {
                        ToolError::new("Every slide is skipped; there is nothing to export.")
                    })?,
            }],
            _ => files
                .deck
                .slides
                .iter()
                .filter(|id| !files.deck.skipped.contains(id))
                .cloned()
                .collect(),
        };
        if shown.is_empty() {
            return Err(ToolError::new("Every slide is skipped; there is nothing to export."));
        }

        let mut pack = self.pack(&files);
        let own = pack.clone();
        let refitted = format == "pptx" && fonts == "standard";
        if format != "pptx" {
            pack = self.packs().drawn(&pack);
        } else if refitted {
            let theme = standard_fonts(&pack.theme);
            pack = Arc::new(Pack { theme, ..Pack::clone(&pack) });
        }
        let theme = &pack.theme;
        let mut scenes: Vec<Scene> = Vec::new();
        for id in &shown {
            let slide = files.slides.get(id).ok_or_else(|| {
                ToolError::new(format!(
                    "Slide `{id}` could not be read, so the deck was not exported."
                ))
            })?;
            let mut scene = self.lay_out_slide(&path, slide, &pack).await;
            // A box nobody has written in is a hint on the canvas, and nothing in a file.
            let hints = relayout::hints(slide);
            scene.items.retain(|i| !hints.contains(&&*i.id));
            scenes.push(scene);
        }
        // Slides are named by their place in the deck, as the tools take them.
        let number =
            |id: &String| files.deck.slides.iter().position(|s| s == id).map_or(0, |at| at + 1);
        let mut tight = Vec::new();
        if refitted {
            for scene in &mut scenes {
                let n = number(&scene.slide);
                for id in refit(scene) {
                    let id = id.split('#').next().unwrap_or_default();
                    tight.push(format!(
                        "Slide {n}: `{id}` runs past its frame in standard fonts, even at a smaller size; cut some of its words."
                    ));
                }
            }
        }

        // Nothing that would identify this machine or open the canvas leaves in a file.
        let secrets = self.secrets(engine);
        let mut leaks: Vec<Finding> = Vec::new();
        for scene in &scenes {
            let notes = if ["pptx", "html", "script"].contains(&format) {
                files.notes.get(&scene.slide)
            } else {
                None
            };
            leaks.extend(check::leaks(scene, notes.map(String::as_str), &secrets));
        }
        // Every file but a picture carries the deck's title.
        if format != "png"
            && let Some(why) = check::leak(&files.deck.title, &secrets)
        {
            leaks.push(Finding {
                slide: String::new(),
                element: None,
                rule: "leak",
                level: Level::Error,
                message: format!("The deck's title holds {why}; change it before exporting."),
            });
        }
        // The HTML names each slide by its title for screen readers, even a title the layout
        // leaves off the page, and the script says them.
        if format == "html" || format == "script" {
            for id in &shown {
                let title = files.slides[id].title().map(deck_model::markup::plain);
                if let Some(why) = title.and_then(|t| check::leak(&t, &secrets)) {
                    leaks.push(Finding {
                        slide: id.clone(),
                        element: None,
                        rule: "leak",
                        level: Level::Error,
                        message: format!(
                            "The title of slide `{id}` holds {why}; change it before exporting."
                        ),
                    });
                }
            }
        }
        if !leaks.is_empty() {
            let said: Vec<String> = leaks.iter().map(|f| f.message.clone()).collect();
            return Err(ToolError::new(format!("Nothing was exported. {}", said.join(" "))));
        }

        let findings = if refitted {
            // Whether it fits is said of the slides as they are written, in the notes, and a
            // diagram's labels are measured in those fonts. The rest is about the deck itself.
            let mut found = self.findings(&path, &given, &shown, &own).await;
            found.retain(|f| f.rule != "fit" && f.rule != "diagram");
            let written = self.findings(&path, &given, &shown, &pack).await;
            found.extend(written.into_iter().filter(|f| f.rule == "diagram"));
            found
        } else {
            self.findings(&path, &given, &shown, &pack).await
        };
        let warnings: Vec<Finding> = findings
            .into_iter()
            .filter(|f| f.level == Level::Error || matches!(f.rule, "placeholder" | "chart"))
            // Of the slides, a talk track has only the titles.
            .filter(|f| format != "script" || f.rule == "facts")
            .collect();
        let ext = match format {
            "png" => format!("{}.png", shown[0]),
            "script" => "script.md".into(),
            other => other.to_string(),
        };
        let file = out_path(self.root(), &path, &ext);
        let author = match format {
            "pptx" | "pdf" | "html" => {
                let root = self.root().to_path_buf();
                tokio::task::spawn_blocking(move || crate::author::author(&root))
                    .await
                    .map_err(|e| ToolError::new(e.to_string()))?
            }
            _ => None,
        };
        let (bytes, mut notes) = match format {
            "pptx" => {
                let asked: Vec<_> = scenes
                    .iter()
                    .map(|s| blocks::native(engine, self.shelf.fonts(), s, &pack, &secrets))
                    .collect();
                let blocks: Vec<_> = stream::iter(asked).buffered(AT_ONCE).collect().await;
                let slides: Vec<SlideOut> = scenes
                    .iter()
                    .zip(&blocks)
                    .map(|(scene, native)| SlideOut {
                        scene,
                        number: Some(number(&scene.slide)),
                        blocks: Some(&native.blocks),
                        problems: Some(&native.problems),
                        slide: &files.slides[&scene.slide],
                        notes: files.notes.get(&scene.slide).map(String::as_str),
                    })
                    .collect();
                let title = files.deck.title.clone();
                let all: Vec<&Scene> = scenes.iter().collect();
                let mut pictures =
                    pictures(self.shelf.fonts(), &self.root().join(&path), &all, For::PowerPoint)
                        .await;
                for native in &blocks {
                    pictures.extend(native.pictures.clone());
                }
                let media = Media { pictures, ..Media::default() };
                let mut leaks: Vec<String> =
                    blocks.iter().flat_map(|b| b.leaks.iter().cloned()).collect();
                leaks.extend(picture_leaks(&media, &secrets));
                if !leaks.is_empty() {
                    return Err(ToolError::new(format!(
                        "Nothing was exported. {}",
                        leaks.join(" ")
                    )));
                }
                // Nothing in it was looked at when the deck was.
                let clean = |mut template: Option<Template>| {
                    template.iter_mut().for_each(|t| {
                        t.pictures(|kind, bytes| match kind {
                            "png" => crate::raster::plain_png(bytes),
                            "jpg" | "jpeg" => crate::raster::plain_jpeg(bytes),
                            _ => None,
                        })
                    });
                    let texts = template.as_ref().map_or(Ok(Vec::new()), Template::texts)?;
                    match texts.iter().find_map(|text| check::leak(text, &secrets)) {
                        Some(why) => Err(format!("holds {why}")),
                        None => Ok(template),
                    }
                };
                let (mut template, problem) =
                    match self.packs().template(&pack.name).and_then(clean) {
                        Ok(template) => (template, None),
                        Err(why) => (None, Some(why)),
                    };
                if fonts == "standard" {
                    template.iter_mut().for_each(Template::in_standard_fonts);
                }
                let template = template.as_ref();
                let written = pptx::write(
                    &title,
                    author.as_deref(),
                    theme,
                    &pack.layouts,
                    template,
                    &slides,
                    &media,
                )
                .map_err(|e| ToolError::new(format!("The deck could not be written: {e}")))?;
                let mut notes = written.notes;
                notes.extend(problem.map(|why| {
                    format!(
                        "The pack's `template.pptx` {why}, so the file has layouts made from the pack instead."
                    )
                }));
                (written.bytes, notes)
            }
            "script" => {
                let titles: Vec<Option<String>> = shown
                    .iter()
                    .map(|id| files.slides[id].title().map(deck_model::markup::plain))
                    .collect();
                let slides: Vec<ScriptSlide> = shown
                    .iter()
                    .zip(&scenes)
                    .zip(&titles)
                    .map(|((id, scene), title)| ScriptSlide {
                        title: title.as_deref(),
                        notes: files.notes.get(id).map(String::as_str),
                        steps: html::steps(&files.slides[id].elements)
                            .into_iter()
                            .filter(|(_, e)| !scene.parts(e).is_empty())
                            .map(|(step, _)| step)
                            .collect::<HashSet<_>>()
                            .len(),
                    })
                    .collect();
                // By title too, as the script counts only the slides that are shown.
                let silent = script::silent(&slides);
                let named = silent.iter().map(|at| {
                    let title = titles[at - 1].as_deref().unwrap_or("untitled");
                    format!("{} ({title})", number(&shown[at - 1]))
                });
                let named: Vec<String> = named.collect();
                let notes = match named.len() {
                    0 => Vec::new(),
                    1 => vec![format!("There are no speaker notes for slide {}.", named[0])],
                    _ => {
                        vec![format!("There are no speaker notes for slides {}.", named.join(", "))]
                    }
                };
                (script::write(&files.deck.title, &slides).into_bytes(), notes)
            }
            _ => {
                // Pictures draw what other canvases send for their embeds, so that is scanned
                // too, for every slide, before anything is drawn.
                let page = Rect { x: 0.0, y: 0.0, w: PAGE_W, h: PAGE_H };
                let mut pictures = Vec::new();
                let mut drawn: Vec<String> = Vec::new();
                let who = if format == "html" { For::Browser } else { For::Render };
                let mut notes = Vec::new();
                let folder = self.root().join(&path);
                let asked: Vec<_> = scenes
                    .iter()
                    .map(|s| media(engine, self.shelf.fonts(), &folder, s, &page, who))
                    .collect();
                let found: Vec<_> = stream::iter(asked).buffered(AT_ONCE).collect().await;
                for (scene, media) in scenes.iter().zip(found) {
                    for item in scene.leaves() {
                        if let ItemKind::Image(picture) = &item.kind
                            && !media.pictures.contains_key(&picture.src)
                        {
                            notes.push(format!(
                                "Slide {}: the picture `{}` could not be read, so the {format} shows a placeholder.",
                                number(&scene.slide),
                                picture.src
                            ));
                        }
                    }
                    let mut ids: Vec<&String> = media.blocks.keys().collect();
                    ids.sort();
                    for id in ids {
                        let block = &media.blocks[id];
                        if let Some(why) =
                            check::leak(&format!("{}\n{}", block.title, block.svg), &secrets)
                        {
                            drawn.push(format!(
                                "The embed `{id}` shows {why}; change it at its source before exporting."
                            ));
                        }
                    }
                    for leak in picture_leaks(&media, &secrets) {
                        if !drawn.contains(&leak) {
                            drawn.push(leak);
                        }
                    }
                    // 1920 pixels wide for a picture: sharp on a projector and in a document.
                    let width = if format == "png" { 1920.0 } else { 1280.0 };
                    pictures.push(svg::view(scene, theme, &page, width, &media));
                }
                if !drawn.is_empty() {
                    return Err(ToolError::new(format!(
                        "Nothing was exported. {}",
                        drawn.join(" ")
                    )));
                }
                let fonts = self.shelf.fonts();
                let title = files.deck.title.clone();
                if format == "html" {
                    let titles: Vec<Option<String>> = shown
                        .iter()
                        .map(|id| files.slides[id].title().map(deck_model::markup::plain))
                        .collect();
                    let slides: Vec<html::HtmlSlide> = shown
                        .iter()
                        .zip(&pictures)
                        .zip(&titles)
                        .map(|((id, svg), title)| html::HtmlSlide {
                            svg,
                            title: title.as_deref(),
                            notes: files.notes.get(id).map(String::as_str),
                            transition: files.slides[id].transition.as_ref(),
                            // One the layout leaves off the page would be a step with nothing to see.
                            steps: html::steps(&files.slides[id].elements)
                                .into_iter()
                                .filter(|(_, e)| {
                                    scenes.iter().any(|s| s.slide == *id && !s.parts(e).is_empty())
                                })
                                .collect(),
                        })
                        .collect();
                    let families = [theme.heading_font.as_str(), theme.body_font.as_str()];
                    let faces = html::faces(fonts.database(), &families);
                    let faces: Vec<html::FontFace> = faces
                        .iter()
                        .map(|(family, weight, ttf)| html::FontFace {
                            family,
                            weight: *weight,
                            ttf,
                        })
                        .collect();
                    (html::write(&title, author.as_deref(), &slides, &faces).into_bytes(), notes)
                } else {
                    let pdf = format == "pdf";
                    let bytes = tokio::task::spawn_blocking(move || {
                        if pdf {
                            deck_export::pdf::write(
                                &title,
                                author.as_deref(),
                                &pictures,
                                fonts.database().clone(),
                            )
                        } else {
                            canvas_engine::render::svg_to_png(&pictures[0], &fonts, 1.0)
                        }
                    })
                    .await
                    .map_err(|e| ToolError::new(e.to_string()))?
                    .map_err(|e| ToolError::new(format!("The {format} could not be drawn: {e}")))?;
                    (bytes, notes)
                }
            }
        };
        notes.extend(tight);
        notes.extend(self.pack_problem(&files));
        let (root, out, size) = (self.root().to_path_buf(), file.clone(), bytes.len());
        let bytes =
            tokio::task::spawn_blocking(move || write_out(&root, &out, &bytes).map(|()| bytes))
                .await
                .map_err(|e| ToolError::new(e.to_string()))?
                .map_err(|e| {
                    ToolError::new(format!("`{}` could not be written: {e}", file.display()))
                })?;
        let relative = crate::slashed(file.strip_prefix(self.root()).unwrap_or(&file));
        let said = json!({
            "deck": path,
            "file": relative,
            "format": format,
            "fonts": fonts,
            "slides": shown.len(),
            "skipped": files.deck.skipped.len(),
            "bytes": size,
            "warnings": warnings,
            "notes": notes,
        });
        Ok((said, bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_go_to_build_beside_the_deck_path() {
        let root = Path::new("/r");
        assert_eq!(out_path(root, "decks/q1.deck", "pptx"), Path::new("/r/build/decks/q1.pptx"));
        assert_eq!(out_path(root, "q1.deck", "s-1.png"), Path::new("/r/build/q1.s-1.png"));
    }
}
