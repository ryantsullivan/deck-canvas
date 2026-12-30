//! A vector PDF of the deck: each slide's SVG (the same one the canvas and `look` draw) becomes
//! one page through svg2pdf, with the pack's fonts embedded as subsets so the text stays text.
//! The file carries no dates, so the same deck gives the same bytes.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Context;
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, TextStr};
use svg2pdf::usvg::{self, fontdb};

/// The page in points: 13.333 by 7.5 inches.
const PAGE_W: f32 = 960.0;
const PAGE_H: f32 = 540.0;

/// Write one page per slide SVG. `fonts` must hold every family the SVGs name.
pub fn write(
    title: &str,
    author: Option<&str>,
    slides: &[String],
    fonts: Arc<fontdb::Database>,
) -> anyhow::Result<Vec<u8>> {
    let options = usvg::Options { fontdb: fonts, ..usvg::Options::default() };
    let mut alloc = Ref::new(1);
    let catalog = alloc.bump();
    let tree_ref = alloc.bump();
    let info = alloc.bump();
    let mut pdf = Pdf::new();
    let mut pages = Vec::new();
    for (n, svg) in slides.iter().enumerate() {
        let tree = usvg::Tree::from_str(svg, &options)
            .with_context(|| format!("slide {} could not be read as SVG", n + 1))?;
        let (chunk, root) = svg2pdf::to_chunk(&tree, svg2pdf::ConversionOptions::default())
            .map_err(|e| anyhow::anyhow!("slide {} could not be converted: {e}", n + 1))?;
        let mut map = HashMap::new();
        let chunk = chunk.renumber(|old| *map.entry(old).or_insert_with(|| alloc.bump()));
        let root = map[&root];
        let (page, content) = (alloc.bump(), alloc.bump());
        let name = Name(b"S1");
        let mut stream = Content::new();
        stream.save_state();
        // The slide's form is a unit square; stretch it over the page.
        stream.transform([PAGE_W, 0.0, 0.0, PAGE_H, 0.0, 0.0]);
        stream.x_object(name);
        stream.restore_state();
        pdf.stream(content, &stream.finish());
        let mut p = pdf.page(page);
        p.media_box(Rect::new(0.0, 0.0, PAGE_W, PAGE_H));
        p.parent(tree_ref);
        p.contents(content);
        p.resources().x_objects().pair(name, root);
        p.finish();
        pdf.extend(&chunk);
        pages.push(page);
    }
    pdf.catalog(catalog).pages(tree_ref);
    pdf.pages(tree_ref).count(pages.len() as i32).kids(pages);
    let mut about = pdf.document_info(info);
    about.title(TextStr(title)).producer(TextStr("deck-canvas"));
    if let Some(author) = author {
        about.author(TextStr(author));
    }
    about.finish();
    Ok(pdf.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_page_per_slide_with_vector_text() {
        let mut db = fontdb::Database::new();
        db.load_fonts_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/neutral/fonts"));
        let svg = |text: &str| {
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="1280" height="720" viewBox="0 0 1280 720"><rect width="1280" height="720" fill="#fff"/><text x="80" y="120" font-family="Inter" font-size="40">{text}</text></svg>"##
            )
        };
        let bytes = write("Pilot", Some("Pat"), &[svg("One"), svg("Two")], Arc::new(db)).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("%PDF-"));
        assert!(text.contains("/Author (Pat)"));
        assert!(text.contains("/Count 2"), "two pages");
        assert!(text.contains("/FontFile2"), "the font is embedded");
        assert!(text.contains("/MediaBox [0 0 960 540]"));
        let again = write(
            "Pilot",
            Some("Pat"),
            &[svg("One"), svg("Two")],
            Arc::new({
                let mut db = fontdb::Database::new();
                db.load_fonts_dir(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../packs/neutral/fonts"
                ));
                db
            }),
        )
        .unwrap();
        assert_eq!(bytes, again, "the same deck gives the same bytes");
    }
}
