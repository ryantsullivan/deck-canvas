//! Write a deck folder as a `.pptx`, with a `.pdf` and an `.html` beside it, with the neutral pack:
//! `write_pptx <folder.deck> <out.pptx> [template.pptx]`.
//! CI's fidelity job uses it on `examples/sample.deck`, and it fails when check finds an error.

use std::path::Path;

use deck_export::media::{Media, Picture};
use deck_export::pptx::{self, SlideOut};
use deck_export::pptx_template::Template;
use deck_model::check;
use deck_model::layout::{ItemKind, Rows, Sources, Theme, lay_out, neutral_layouts};
use deck_model::model::read_deck;
use deck_model::picture;
use deck_model::web::file::read_file;

/// Drawing modules come from the deck folder; CSV data is not read by this example.
struct Folder<'a>(&'a Path);

impl Sources for Folder<'_> {
    fn rows(&self, _: &str) -> Result<Rows, String> {
        Err("CSV data is not read by this example".to_string())
    }

    fn module(&self, path: &str) -> Result<String, String> {
        std::fs::read_to_string(self.0.join(path)).map_err(|e| format!("`{path}`: {e}"))
    }

    fn picture(&self, path: &str) -> Result<(f64, f64), String> {
        let bytes = std::fs::read(self.0.join(path)).map_err(|e| format!("`{path}`: {e}"))?;
        let info = picture::read(&bytes).map_err(|p| format!("`{path}`: {p:?}"))?;
        Ok((info.width, info.height))
    }
}

/// The neutral pack's fonts.
const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/neutral/fonts");

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let ([_, folder, out] | [_, folder, out, _]) = args.as_slice() else {
        anyhow::bail!("usage: write_pptx <folder.deck> <out.pptx> [template.pptx]");
    };
    let template = args.get(3).map(std::fs::read).transpose()?;
    let template = template.map(|bytes| Template::read(&bytes)).transpose();
    let template = template.map_err(|why| anyhow::anyhow!("The template {why}"))?;
    let folder = Path::new(folder);
    let deck = read_deck("deck.json", &std::fs::read(folder.join("deck.json"))?)?;
    let (layouts, theme) = (neutral_layouts(), Theme::neutral());
    for font in std::fs::read_dir(FONTS)?.flatten() {
        deck_model::fonts::add(&std::fs::read(font.path())?);
    }
    let sources = Folder(folder);
    let targets = check::Targets::neutral();
    let (mut scenes, mut findings) = (Vec::new(), Vec::new());
    for id in deck.slides.iter().filter(|id| !deck.skipped.contains(id)) {
        let file = format!("slides/{id}.html");
        let read = read_file(id, &std::fs::read(folder.join(&file))?);
        let (slide, _) = read.map_err(|why| anyhow::anyhow!("{file}: {why}"))?;
        let notes = std::fs::read_to_string(folder.join("notes").join(format!("{id}.md"))).ok();
        let scene = lay_out(&slide, &layouts, &theme, &sources);
        let cx = check::Context {
            theme: &theme,
            targets: &targets,
            rules: &deck_model::pack::Pack::neutral().rules,
            notes: notes.as_deref(),
            purpose: deck.purpose,
        };
        findings.extend(check::check_slide(&slide, &scene, &cx));
        scenes.push((scene, slide, notes));
    }
    let slides: Vec<SlideOut> = scenes
        .iter()
        .map(|(scene, slide, notes)| SlideOut {
            scene,
            slide,
            number: None,
            notes: notes.as_deref(),
            blocks: None,
            problems: None,
        })
        .collect();
    for f in &findings {
        eprintln!("{} {:?} {}: {}", f.slide, f.level, f.rule, f.message);
    }
    // The sample is the fidelity fixture, so it must pass check with no errors.
    if findings.iter().any(|f| f.level == check::Level::Error) {
        anyhow::bail!("check found errors in {}", folder.display());
    }
    let mut media = Media::default();
    for (scene, ..) in &scenes {
        for item in scene.leaves() {
            let ItemKind::Image(p) = &item.kind else { continue };
            let bytes = std::fs::read(folder.join(&p.src))?;
            let Ok(info) = picture::read(&bytes) else { continue };
            let file = Picture::File { kind: info.kind, bytes, png: None };
            media.pictures.insert(p.src.clone(), file);
        }
    }
    let written =
        pptx::write(&deck.title, None, &theme, &layouts, template.as_ref(), &slides, &media)?;
    for note in &written.notes {
        eprintln!("{note}");
    }
    if let Some(dir) = Path::new(out).parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(out, &written.bytes)?;
    // Beside it, our own vector PDF, drawn from the same SVG as the canvas, on the pack's fonts.
    let pages: Vec<String> = scenes
        .iter()
        .map(|(scene, ..)| deck_export::svg::slide(scene, &theme, 1280.0, &media))
        .collect();
    let mut fonts = svg2pdf::usvg::fontdb::Database::new();
    fonts.load_fonts_dir(FONTS);
    fonts.set_sans_serif_family(&theme.body_font);
    // And the offline HTML deck, with the pack's regular and bold faces inlined.
    let faces = deck_export::html::faces(&fonts, &[theme.body_font.as_str()]);
    let faces: Vec<deck_export::html::FontFace> = faces
        .iter()
        .map(|(family, weight, ttf)| deck_export::html::FontFace { family, weight: *weight, ttf })
        .collect();
    let html_slides: Vec<deck_export::html::HtmlSlide> = pages
        .iter()
        .zip(&scenes)
        .map(|(svg, (.., notes))| deck_export::html::HtmlSlide {
            svg,
            title: None,
            notes: notes.as_deref(),
            transition: None,
            steps: Vec::new(),
        })
        .collect();
    let html = deck_export::html::write(&deck.title, None, &html_slides, &faces);
    std::fs::write(Path::new(out).with_extension("html"), html)?;
    let pdf = deck_export::pdf::write(&deck.title, None, &pages, std::sync::Arc::new(fonts))?;
    std::fs::write(Path::new(out).with_extension("pdf"), pdf)?;
    // Beside the file, each slide as SVG, to compare with what LibreOffice draws.
    if std::env::var_os("WRITE_SVG").is_some() {
        for (n, (scene, ..)) in scenes.iter().enumerate() {
            let svg = deck_export::svg::slide(scene, &theme, 1280.0, &media);
            std::fs::write(format!("{out}.{}.svg", n + 1), svg)?;
        }
    }
    println!("{out}: {} slides, {} bytes", slides.len(), written.bytes.len());
    Ok(())
}
