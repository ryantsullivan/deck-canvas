//! The PowerPoint writer: a presentation with one master, one blank layout, a theme taken from
//! the pack, one slide per scene, speaker notes, and native charts.

use std::collections::HashMap;
use std::fmt::Write;

use deck_model::fit::{LINE_HEIGHT, bullet_step, spaced};
use deck_model::fonts;
use deck_model::layout::{
    ChartScene, Item, ItemKind, Layout, PAGE_H, PAGE_W, PictureScene, SHAPES, Scene, TextStyle,
    Theme, contrast,
};
use deck_model::markup::{Paragraph, from_right};
use deck_model::model::{Rect, Slide};
use deck_model::picture::Kind;

use crate::media::{Media, Picture};
use crate::pptx_look::Ground;
use crate::pptx_template::Template;
use crate::xml::{DECL, esc, hex};
use crate::zip::Zip;
use crate::{chart, pptx_diagram, pptx_layouts};

/// The extension that records an embed's reference on its shape. PowerPoint keeps extensions it
/// does not know.
const EMBED_EXT: &str = "{6B1C2E4F-3A5D-4C7E-9F10-2D3E4F5A6B7C}";
const EMBED_NS: &str = "urn:canvas-design:embed:1";

/// The extension that holds a picture's SVG, which PowerPoint 2016 and later show.
const SVG_EXT: &str = "{96DAC541-7B7A-43D3-8B79-37D633B846F1}";
const SVG_NS: &str = "http://schemas.microsoft.com/office/drawing/2016/SVG/main";

/// English Metric Units per inch.
pub(crate) const EMU: f64 = 914_400.0;

pub(crate) const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub(crate) const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const NS_PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const CT: &str = "application/vnd.openxmlformats-officedocument";

/// One slide to write.
pub struct SlideOut<'a> {
    pub scene: &'a Scene,
    /// The slide the scene is of, for its layout and the zones its texts are in.
    pub slide: &'a Slide,
    /// Its place in the whole deck, for the notes, when some slides are left out.
    pub number: Option<usize>,
    /// Speaker notes, in the light markup.
    pub notes: Option<&'a str>,
    /// The shapes that stand for each embed, by its id. One that is not here is a placeholder.
    pub blocks: Option<&'a HashMap<String, StandIn>>,
    /// Why the others could not be drawn, by the id of the embed.
    pub problems: Option<&'a HashMap<String, String>>,
}

/// What stands for an embedded block: shapes of PowerPoint's own, and the block's title, which is
/// what a screen reader says for them.
#[derive(Clone, Debug, PartialEq)]
pub struct StandIn {
    pub items: Vec<Item>,
    pub title: String,
}

/// A written file, with what it could not hold as it is on the canvas.
pub struct Written {
    pub bytes: Vec<u8>,
    pub notes: Vec<String>,
}

/// The least contrast large text can be read at.
const READABLE: f64 = 3.0;

pub(crate) fn emu(inches: f64) -> i64 {
    if inches.is_finite() { (inches * EMU).round() as i64 } else { 0 }
}

pub(crate) fn xfrm(rect: &Rect, tag: &str) -> String {
    format!(
        "<{tag}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></{tag}>",
        emu(rect.x),
        emu(rect.y),
        emu(rect.w).max(0),
        emu(rect.h).max(0)
    )
}

pub(crate) fn solid(color: &str) -> String {
    format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(color))
}

pub(crate) fn points(size: f64) -> i64 {
    (size * 100.0).round().clamp(100.0, 400_000.0) as i64
}

/// The line spacing that sets lines 1.2 times the type size apart, as the canvas does. PowerPoint
/// counts it from the spacing the font asks for, so a font no pack ships keeps PowerPoint's own.
pub(crate) fn line_spacing(font: &str) -> String {
    let natural = if fonts::has(font) { fonts::line(font) } else { None };
    match natural.map(|line| LINE_HEIGHT / line).filter(|s| (s - 1.0).abs() > 0.01) {
        Some(s) => {
            let percent = (s * 1000.0).round() as i64 * 100;
            format!("<a:lnSpc><a:spcPct val=\"{percent}\"/></a:lnSpc>")
        }
        None => String::new(),
    }
}

/// The text of a frame: paragraphs of runs, bullets indented by level.
pub(crate) fn paragraphs(paras: &[Paragraph], style: &TextStyle, theme: &Theme) -> String {
    frame_text(paras, style, theme, false)
}

/// The same for a placeholder with `held`: it then says all that it would else take from the master
/// of a template, so its lines are where the canvas has them.
fn frame_text(paras: &[Paragraph], style: &TextStyle, theme: &Theme, held: bool) -> String {
    let algn = match style.align.as_str() {
        "center" => "ctr",
        "right" => "r",
        _ => "l",
    };
    let sz = points(style.size);
    let font = esc(&style.font);
    let mut spacing = line_spacing(&style.font);
    if held && spacing.is_empty() {
        spacing = "<a:lnSpc><a:spcPct val=\"100000\"/></a:lnSpc>".into();
    }
    let none = |tag: &str| {
        if held { format!("<a:{tag}><a:spcPts val=\"0\"/></a:{tag}>") } else { String::new() }
    };
    let (before, after) = (none("spcBef"), none("spcAft"));
    let marks = if held { "<a:buClrTx/><a:buSzTx/>" } else { "" };
    let run_attrs = if held {
        " i=\"0\" u=\"none\" strike=\"noStrike\" cap=\"none\" spc=\"0\" baseline=\"0\""
    } else {
        ""
    };
    let apart = "<a:spcBef><a:spcPts val=\"300\"/></a:spcBef>";
    let mut out = String::new();
    for (i, p) in paras.iter().enumerate() {
        let from_the_right = from_right(&p.plain());
        let rtl = if from_the_right { " rtl=\"1\"" } else { "" };
        // `rtl` would move a bullet to the right too, so there marks around the words do it.
        let (open, close) =
            if from_the_right && p.bullet > 0 { ("\u{202b}", "\u{202c}") } else { ("", "") };
        if p.bullet > 0 {
            let level = u32::from(p.bullet - 1);
            let step = emu(bullet_step(style.size));
            let margin = step * i64::from(level + 1);
            let _ = write!(
                out,
                "<a:p><a:pPr marL=\"{margin}\" lvl=\"{level}\" indent=\"-{step}\" algn=\"{algn}\">\
{spacing}{apart}{after}{marks}<a:buFont typeface=\"Arial\"/><a:buChar char=\"&#8226;\"/></a:pPr>"
            );
        } else {
            let before = if spaced(paras, i) { apart } else { &before };
            let _ = write!(
                out,
                "<a:p><a:pPr marL=\"0\" indent=\"0\" algn=\"{algn}\"{rtl}>{spacing}{before}{after}<a:buNone/></a:pPr>"
            );
        }
        let runs: Vec<_> = p.runs.iter().filter(|r| !r.text.is_empty()).collect();
        for (i, run) in runs.iter().enumerate() {
            let open = if i == 0 { open } else { "" };
            let close = if i + 1 == runs.len() { close } else { "" };
            let color = if run.accent { &theme.accent } else { &style.color };
            let _ = write!(
                out,
                "<a:r><a:rPr lang=\"en-US\" sz=\"{sz}\" b=\"{}\"{run_attrs} dirty=\"0\">{}<a:latin typeface=\"{font}\"/>\
<a:cs typeface=\"{font}\"/></a:rPr><a:t>{open}{}{close}</a:t></a:r>",
                u8::from(style.bold || run.bold),
                solid(color),
                esc(&run.text)
            );
        }
        let _ = write!(out, "<a:endParaRPr lang=\"en-US\" sz=\"{sz}\" dirty=\"0\"/></a:p>");
    }
    if paras.is_empty() {
        let _ = write!(out, "<a:p><a:endParaRPr lang=\"en-US\" sz=\"{sz}\" dirty=\"0\"/></a:p>");
    }
    out
}

/// How text sits in its frame. A list style follows it.
pub(crate) fn body_pr(style: &TextStyle, inset: f64) -> String {
    let anchor = match style.anchor.as_str() {
        "middle" => "ctr",
        "bottom" => "b",
        _ => "t",
    };
    let i = emu(inset);
    format!(
        "<a:bodyPr wrap=\"square\" lIns=\"{i}\" tIns=\"{i}\" rIns=\"{i}\" bIns=\"{i}\" anchor=\"{anchor}\" rtlCol=\"0\">\
<a:noAutofit/></a:bodyPr>"
    )
}

pub(crate) struct SlideWriter<'a> {
    pub(crate) theme: &'a Theme,
    pub(crate) next_id: u32,
    pub(crate) shapes: String,
    /// Charts on this slide, by relationship id, in order.
    charts: Vec<(&'a ChartScene, String)>,
    pub(crate) notes: &'a mut Vec<String>,
    /// The slides with a chart whose axis is held, in order.
    held: &'a mut Vec<usize>,
    pub(crate) slide_no: usize,
    /// How many groups the writer is inside, and the tables to write after the outermost one.
    pub(crate) depth: usize,
    pub(crate) after: String,
    /// The id and preset of each element's shape, for connectors.
    pub(crate) ids: HashMap<&'a str, (u32, &'a str)>,
    media: &'a Media,
    /// The pictures this slide shows, by `src`, in the order of their relationships.
    pictures: Vec<&'a str>,
    /// Extra content for the next shape's `<p:cNvPr>`, such as an embed's reference.
    cnv_extra: String,
    /// What a screen reader says for that shape.
    cnv_descr: String,
    blocks: Option<&'a HashMap<String, StandIn>>,
    problems: Option<&'a HashMap<String, String>>,
    /// The placeholders of the layout still to fill, by the id of the text that fills each.
    pub(crate) holders: HashMap<String, String>,
    /// The addresses its words link to, in the order of their relationships.
    pub(crate) links: Vec<String>,
}

impl<'a> SlideWriter<'a> {
    pub(crate) fn id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    #[allow(clippy::too_many_arguments)]
    fn shape(
        &mut self,
        item: &'a Item,
        preset: &'a str,
        fill: Option<&str>,
        line: Option<(&str, bool, f64)>,
        text: Option<(&[Paragraph], &TextStyle, f64)>,
        text_box: bool,
    ) {
        let id = self.id();
        self.ids.insert(&item.id, (id, preset));
        let fill = fill.map(solid).unwrap_or_else(|| "<a:noFill/>".into());
        let line = match line {
            Some((color, dashed, weight)) => format!(
                "<a:ln w=\"{}\">{}{}</a:ln>",
                weight * 12_700.0,
                solid(color),
                if dashed { "<a:prstDash val=\"dash\"/>" } else { "" }
            ),
            None => "<a:ln><a:noFill/></a:ln>".into(),
        };
        let holder = if text_box && self.depth == 0 { self.holders.remove(&item.id) } else { None };
        let tx = match text {
            Some((paras, style, inset)) => format!(
                "<p:txBody>{}<a:lstStyle/>{}</p:txBody>",
                match holder {
                    // A template's own may be turned, in columns or centred as a block.
                    Some(_) => body_pr(style, inset).replacen(
                        "<a:bodyPr ",
                        "<a:bodyPr rot=\"0\" vert=\"horz\" numCol=\"1\" anchorCtr=\"0\" ",
                        1
                    ),
                    None => body_pr(style, inset),
                },
                frame_text(paras, style, self.theme, holder.is_some())
            ),
            None => String::new(),
        };
        let cnv = self.cnv_end();
        let kind = match &holder {
            Some(holder) => {
                format!("<p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr>{holder}</p:nvPr>")
            }
            None if text_box => "<p:cNvSpPr txBox=\"1\"/><p:nvPr/>".into(),
            None => "<p:cNvSpPr/><p:nvPr/>".into(),
        };
        let _ = write!(
            self.shapes,
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"{cnv}{kind}</p:nvSpPr>\
<p:spPr>{}<a:prstGeom prst=\"{preset}\"><a:avLst/></a:prstGeom>{fill}{line}</p:spPr>{tx}</p:sp>",
            esc(&item.id),
            xfrm(&item.rect, "a:xfrm"),
        );
    }

    /// The slide number, or a footer with its words, in the place and look the layout has for it.
    fn running(&mut self, tag: &str, words: Option<&str>, number: usize) {
        let id = self.id();
        let (name, text) = match words {
            Some(words) => {
                let words = esc(words);
                ("Footer", format!("<a:r><a:rPr lang=\"en-US\"/><a:t>{words}</a:t></a:r>"))
            }
            None => (
                "Slide number",
                format!(
                    "<a:fld id=\"{{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}}\" type=\"slidenum\"><a:rPr lang=\"en-US\"/><a:t>{number}</a:t></a:fld>"
                ),
            ),
        };
        let _ = write!(
            self.shapes,
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
<p:nvPr>{tag}</p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p>{text}</a:p></p:txBody></p:sp>"
        );
    }

    fn placeholder(&mut self, item: &'a Item, label: &str) {
        let style = TextStyle {
            font: self.theme.body_font.clone(),
            size: 11.0,
            color: self.theme.muted.clone(),
            bold: false,
            align: "center".into(),
            anchor: "middle".into(),
        };
        let paras = deck_model::markup::parse(label);
        let muted = self.theme.muted.clone();
        self.shape(
            item,
            "rect",
            None,
            Some((&muted, true, 1.0)),
            Some((&paras, &style, 0.1)),
            false,
        );
    }

    /// The end of the `<p:cNvPr>` being written, with what is kept for it.
    pub(crate) fn cnv_end(&mut self) -> String {
        let descr = match std::mem::take(&mut self.cnv_descr) {
            said if said.is_empty() => String::new(),
            said => format!(" descr=\"{}\"", esc(&said)),
        };
        match std::mem::take(&mut self.cnv_extra) {
            extra if extra.is_empty() => format!("{descr}/>"),
            extra => format!("{descr}>{extra}</p:cNvPr>"),
        }
    }

    /// A picture, cropped to its box when it covers it. An SVG keeps its vectors beside a PNG that
    /// older versions show.
    fn picture(&mut self, item: &'a Item, picture: &'a PictureScene) {
        let found = self.media.pictures.get(&picture.src).filter(|p| embeds(p).is_some());
        let Some(Picture::File { kind, .. }) = found else {
            self.notes.push(format!(
                "Slide {}: the picture `{}` could not be written, so PowerPoint gets a placeholder.",
                self.slide_no, picture.src
            ));
            self.placeholder(item, &format!("Picture `{}`", picture.src));
            return;
        };
        let n = self.pictures.iter().position(|p| *p == picture.src).unwrap_or_else(|| {
            self.pictures.push(&picture.src);
            self.pictures.len() - 1
        });
        let id = self.id();
        self.ids.insert(&item.id, (id, "rect"));
        let (x, y) = picture.crop(&item.rect);
        let (x, y) = ((x * 100_000.0).round() as i64, (y * 100_000.0).round() as i64);
        let crop = if (x, y) == (0, 0) {
            String::new()
        } else {
            format!("<a:srcRect l=\"{x}\" t=\"{y}\" r=\"{x}\" b=\"{y}\"/>")
        };
        let vector = if *kind == Kind::Svg {
            format!(
                "<a:extLst><a:ext uri=\"{SVG_EXT}\"><asvg:svgBlip xmlns:asvg=\"{SVG_NS}\" r:embed=\"rIdSvg{n}\"/></a:ext></a:extLst>"
            )
        } else {
            String::new()
        };
        let cnv = self.cnv_end();
        let _ = write!(
            self.shapes,
            "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"{}\" descr=\"{}\"{cnv}<p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/>\
</p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"rIdPic{n}\">{vector}</a:blip>{crop}<a:stretch><a:fillRect/>\
</a:stretch></p:blipFill><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
            esc(&item.id),
            esc(&picture.alt),
            xfrm(&item.rect, "a:xfrm"),
        );
    }

    pub(crate) fn item(&mut self, item: &'a Item) {
        match &item.kind {
            ItemKind::Text { paragraphs, style } => {
                self.shape(item, "rect", None, None, Some((paragraphs, style, 0.0)), true)
            }
            ItemKind::Shape { preset, fill, line, weight, paragraphs, style } => {
                let preset = if SHAPES.contains(&preset.as_str()) {
                    preset.as_str()
                } else {
                    self.notes.push(format!(
                        "Slide {}: shape `{}` is a `{preset}`, which PowerPoint gets as a rectangle.",
                        self.slide_no, item.id
                    ));
                    "rect"
                };
                let text = (!paragraphs.is_empty()).then_some((
                    paragraphs.as_slice(),
                    style,
                    deck_model::fit::SHAPE_INSET,
                ));
                self.shape(
                    item,
                    preset,
                    fill.as_deref(),
                    line.as_deref().map(|l| (l, false, *weight)),
                    text,
                    false,
                );
            }
            ItemKind::Chart(c) => {
                let Some(part) = chart::chart_xml(c, self.theme, &item.rect) else {
                    self.notes.push(format!(
                        "Slide {}: chart `{}` ({:?}) has no numbers to draw or too small a frame; it is a placeholder.",
                        self.slide_no, item.id, c.spec.chart
                    ));
                    self.placeholder(item, &format!("{:?} chart", c.spec.chart));
                    return;
                };
                for note in part.notes {
                    self.notes
                        .push(format!("Slide {}: chart `{}`: {note}.", self.slide_no, item.id));
                }
                if part.held && part.overlay.is_none() && self.held.last() != Some(&self.slide_no) {
                    self.held.push(self.slide_no);
                }
                self.charts.push((c, part.xml));
                let rel = format!("rId{}", self.charts.len() + 2);
                if part.overlay.is_some() {
                    let name = format!("{} with its lines and arrows", item.id);
                    self.open_group(&name, &item.rect);
                }
                let (id, cnv) = (self.id(), self.cnv_end());
                let _ = write!(
                    self.shapes,
                    "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{}\"{cnv}<p:cNvGraphicFramePr/>\
<p:nvPr/></p:nvGraphicFramePr>{}<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\">\
<c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"{rel}\"/></a:graphicData></a:graphic>\
</p:graphicFrame>",
                    esc(&item.id),
                    xfrm(&item.rect, "p:xfrm")
                );
                if let Some(overlay) = &part.overlay {
                    self.marks(&item.id, &overlay.marks, &c.style);
                    self.shapes.push_str("</p:grpSp>");
                }
            }
            ItemKind::Embed { canvas, src, view } => {
                // Whatever stands for the block keeps the reference, so an import can make it live
                // again.
                let view_attr =
                    view.as_ref().map(|v| format!(" view=\"{}\"", esc(v))).unwrap_or_default();
                let reference = format!(
                    "<a:extLst><a:ext uri=\"{EMBED_EXT}\"><ce:embed xmlns:ce=\"{EMBED_NS}\" kind=\"{}\" src=\"{}\"{view_attr}/></a:ext></a:extLst>",
                    esc(canvas),
                    esc(src)
                );
                if let Some(block) = self.blocks.and_then(|b| b.get(&item.id)) {
                    for part in &block.items {
                        // The block itself, not the title over it.
                        if part.id == item.id {
                            self.cnv_extra = reference.clone();
                            // A picture says its own.
                            if !matches!(part.kind, ItemKind::Image(_)) {
                                self.cnv_descr = block.title.clone();
                            }
                            // Connectors hold on to the chart, table or picture that takes its place.
                            self.ids.insert(&item.id, (self.next_id + 1, "rect"));
                        }
                        self.item(part);
                    }
                    return;
                }
                self.cnv_extra = reference;
                let why = self.problems.and_then(|p| p.get(&item.id));
                self.notes.push(format!(
                    "Slide {}: the embedded {canvas} block `{src}` could not be drawn, so PowerPoint gets a placeholder{}.",
                    self.slide_no,
                    why.map(|w| format!(" ({w})")).unwrap_or_default()
                ));
                let what = match view {
                    Some(view) => format!("{src} · {view}"),
                    None => src.clone(),
                };
                self.placeholder(item, &format!("{canvas}: {what}"));
            }
            ItemKind::Diagram { drawing } => {
                let mut shapes =
                    pptx_diagram::Shapes { next_id: &mut self.next_id, out: &mut self.shapes };
                pptx_diagram::diagram(&mut shapes, &item.id, &item.rect, drawing, self.theme);
            }
            ItemKind::Image(picture) => self.picture(item, picture),
            ItemKind::Icon { drawing, .. } => {
                let mut shapes =
                    pptx_diagram::Shapes { next_id: &mut self.next_id, out: &mut self.shapes };
                let id = pptx_diagram::icon(&mut shapes, &item.id, &item.rect, drawing);
                self.ids.insert(&item.id, (id, "icon"));
            }
            ItemKind::Table(table) if self.depth > 0 => self.grouped_table(item, table),
            ItemKind::Table(table) => self.table(item, table),
            ItemKind::Connector(line) => {
                self.connector(item, line);
                if let Some(label) = &line.label {
                    self.line_label(item, label);
                }
            }
            ItemKind::Group { items, loose: true, .. } => items.iter().for_each(|i| self.item(i)),
            ItemKind::Group { items, .. } => self.group(item, items),
            ItemKind::Frame(frame) => self.frame(item, frame),
            ItemKind::Grid(grid) => self.grid(item, grid),
            ItemKind::Placeholder { label, style: None } => self.placeholder(item, label),
            ItemKind::Placeholder { label, style: Some(style) } => {
                let paras = deck_model::markup::parse(label);
                let muted = self.theme.muted.clone();
                self.shape(
                    item,
                    "rect",
                    None,
                    Some((&muted, true, 1.0)),
                    Some((&paras, style, 0.0)),
                    false,
                );
            }
        }
    }
}

/// The files PowerPoint gets for a picture.
struct Embedded<'a> {
    kind: Kind,
    /// The one every version shows.
    shown: &'a [u8],
    /// An SVG's own.
    vector: Option<&'a [u8]>,
}

fn embeds(picture: &Picture) -> Option<Embedded<'_>> {
    let Picture::File { kind, bytes, png } = picture else { return None };
    Some(match kind {
        Kind::Png | Kind::Jpeg | Kind::Gif => Embedded { kind: *kind, shown: bytes, vector: None },
        Kind::Webp => Embedded { kind: Kind::Png, shown: png.as_deref()?, vector: None },
        Kind::Svg => Embedded { kind: Kind::Png, shown: png.as_deref()?, vector: Some(bytes) },
    })
}

pub(crate) fn tree(shapes: &str) -> String {
    format!(
        "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/>\
<a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>{shapes}</p:spTree>"
    )
}

pub(crate) fn rels(entries: &[(String, &str, String)]) -> String {
    let mut out = format!("{DECL}<Relationships xmlns=\"{NS_PKG_REL}\">");
    for (id, kind, target) in entries {
        let away = if *kind == "hyperlink" { " TargetMode=\"External\"" } else { "" };
        let _ = write!(
            out,
            "<Relationship Id=\"{id}\" Type=\"{REL}/{kind}\" Target=\"{target}\"{away}/>"
        );
    }
    out.push_str("</Relationships>");
    out
}

pub(crate) fn theme_xml(theme: &Theme) -> String {
    let c = |color: &str| format!("<a:srgbClr val=\"{}\"/>", hex(color));
    let series = |i: usize| c(theme.series.get(i).unwrap_or(&theme.accent));
    let fill = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let line = |w: u32| {
        format!(
            "<a:ln w=\"{w}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill><a:schemeClr val=\"phClr\"/>\
</a:solidFill><a:prstDash val=\"solid\"/><a:miter lim=\"800000\"/></a:ln>"
        )
    };
    format!(
        "{DECL}<a:theme xmlns:a=\"{NS_A}\" name=\"deck-canvas\"><a:themeElements>\
<a:clrScheme name=\"deck-canvas\"><a:dk1>{}</a:dk1><a:lt1>{}</a:lt1><a:dk2>{}</a:dk2><a:lt2>{}</a:lt2>\
<a:accent1>{}</a:accent1><a:accent2>{}</a:accent2><a:accent3>{}</a:accent3><a:accent4>{}</a:accent4>\
<a:accent5>{}</a:accent5><a:accent6>{}</a:accent6><a:hlink>{}</a:hlink><a:folHlink>{}</a:folHlink></a:clrScheme>\
<a:fontScheme name=\"deck-canvas\"><a:majorFont><a:latin typeface=\"{}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/>\
</a:majorFont><a:minorFont><a:latin typeface=\"{}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme>\
<a:fmtScheme name=\"deck-canvas\"><a:fillStyleLst>{fill}{fill}{fill}</a:fillStyleLst>\
<a:lnStyleLst>{}{}{}</a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle>\
<a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst>\
<a:bgFillStyleLst>{fill}{fill}{fill}</a:bgFillStyleLst></a:fmtScheme></a:themeElements>\
<a:objectDefaults/><a:extraClrSchemeLst/></a:theme>",
        c(&theme.text),
        c(&theme.background),
        c(&theme.structure),
        c(&theme.background),
        series(0),
        series(1),
        series(2),
        series(3),
        series(4),
        series(5),
        c(&theme.accent),
        c(&theme.muted),
        esc(&theme.heading_font),
        esc(&theme.body_font),
        line(6350),
        line(12700),
        line(19050),
    )
}

pub(crate) const CLR_MAP: &str = "bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" \
accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"";

fn notes_shapes(text: Option<&str>, theme: &Theme) -> String {
    let style = TextStyle {
        font: theme.body_font.clone(),
        size: 12.0,
        color: theme.text.clone(),
        bold: false,
        align: "left".into(),
        anchor: "top".into(),
    };
    let image = "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" \
noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\"/></p:nvPr></p:nvSpPr><p:spPr>\
<a:xfrm><a:off x=\"381000\" y=\"685800\"/><a:ext cx=\"6096000\" cy=\"3429000\"/></a:xfrm>\
<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:sp>";
    let paras = text.map(deck_model::markup::parse).unwrap_or_default();
    format!(
        "{image}<p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
<p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"685800\" y=\"4343400\"/>\
<a:ext cx=\"5486400\" cy=\"4114800\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
<p:txBody><a:bodyPr/><a:lstStyle/>{}</p:txBody></p:sp>",
        paragraphs(&paras, &style, theme)
    )
}

/// Write the slides as a `.pptx`, which names its `author` when there is one.
#[allow(clippy::too_many_arguments)]
pub fn write(
    title: &str,
    author: Option<&str>,
    theme: &Theme,
    layouts: &[Layout],
    template: Option<&Template>,
    slides: &[SlideOut],
    media: &Media,
) -> anyhow::Result<Written> {
    let own;
    let base = match template {
        Some(template) => &template.base,
        None => {
            own = pptx_layouts::base(layouts, theme);
            &own
        }
    };
    let mut zip = Zip::new();
    let on: Vec<&Slide> = slides.iter().map(|s| s.slide).collect();
    let mut notes = template.map(|t| t.lacks(layouts, &on)).unwrap_or_default();
    let mut held = Vec::new();
    let mut overrides = String::new();
    let mut add_override = |part: &str, kind: &str| {
        let _ = write!(overrides, "<Override PartName=\"/{part}\" ContentType=\"{CT}.{kind}\"/>");
    };

    // Write each slide first, so the content types and the presentation can list them all.
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut chart_no = 0;
    let mut last_image = 0;
    // Each picture is written once, however many slides show it.
    let mut written: HashMap<String, (String, Option<String>)> = HashMap::new();
    for (i, slide) in slides.iter().enumerate() {
        let n = i + 1;
        let (layout, holders) = match template {
            Some(template) => template.place(layouts, slide.slide),
            None => pptx_layouts::place(layouts, slide.slide),
        };
        let mut writer = SlideWriter {
            theme,
            next_id: 1,
            shapes: String::new(),
            charts: Vec::new(),
            notes: &mut notes,
            held: &mut held,
            slide_no: slide.number.unwrap_or(n),
            cnv_extra: String::new(),
            cnv_descr: String::new(),
            blocks: slide.blocks,
            problems: slide.problems,
            media,
            pictures: Vec::new(),
            ids: HashMap::new(),
            depth: 0,
            after: String::new(),
            holders,
            links: Vec::new(),
        };
        for item in &slide.scene.items {
            writer.item(item);
        }
        writer.attach();
        let on = template.and_then(|t| t.at(&layout));
        // Charts, tables and lines take the theme's colours; a text may have one of its own.
        let own = slide.scene.leaves().filter_map(|item| match &item.kind {
            ItemKind::Text { style, .. } => Some(&style.color),
            ItemKind::Frame(f) if f.paint.fill.is_none() => {
                f.lines().flat_map(|l| &l.bits).map(|b| &b.color).next()
            }
            _ => None,
        });
        let mut inks = own.chain([&theme.text, &theme.muted, &theme.accent]);
        let hidden = on.is_some_and(|on| match &on.ground {
            Some(Ground::Color(ground)) if !slide.scene.items.is_empty() => inks.any(|ink| {
                contrast(ink, ground) < READABLE && contrast(ink, &theme.background) >= READABLE
            }),
            _ => false,
        });
        if let Some(on) = on {
            let name = &on.name;
            let told = match on.ground {
                _ if hidden => Some(format!(
                    "Text in the pack's colors is hard to read on the background of the template's \"{name}\", so slides on it keep their own background."
                )),
                Some(Ground::Mixed) => Some(format!(
                    "The template's \"{name}\" has a picture or a pattern as its background; look over the text on it in the file."
                )),
                _ => None,
            };
            if let Some(told) = told.filter(|told| !writer.notes.contains(told)) {
                writer.notes.push(told);
            }
            // Made for that background, they would be as hard to read on another.
            for (tag, words) in on.running.iter().filter(|_| !hidden) {
                writer.running(tag, words.as_deref(), n);
            }
        }
        let links = writer.links;
        let (shapes, charts, pictures) = (writer.shapes, writer.charts, writer.pictures);
        let xml = format!(
            "{DECL}<p:sld xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\"><p:cSld>\
{}{}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
            // A template brings its own background.
            if let Some(fill) = &slide.scene.page {
                format!("<p:bg><p:bgPr>{}<a:effectLst/></p:bgPr></p:bg>", solid(fill))
            } else if template.is_some() && !hidden {
                String::new()
            } else {
                format!("<p:bg><p:bgPr>{}<a:effectLst/></p:bgPr></p:bg>", solid(&theme.background))
            },
            tree(&shapes)
        );
        parts.push((format!("ppt/slides/slide{n}.xml"), xml.into_bytes()));
        add_override(&format!("ppt/slides/slide{n}.xml"), "presentationml.slide+xml");

        let mut slide_rels = vec![
            ("rId1".to_string(), "slideLayout", format!("/{}", esc(&layout))),
            ("rId2".to_string(), "notesSlide", format!("../notesSlides/notesSlide{n}.xml")),
        ];
        for (k, href) in links.iter().enumerate() {
            slide_rels.push((format!("rIdLink{k}"), "hyperlink", esc(href)));
        }
        for (k, src) in pictures.into_iter().enumerate() {
            // The base may hold pictures of its own under any name.
            let used = |n: usize| {
                let stem = format!("ppt/media/image{n}.");
                base.parts.keys().any(|part| part.to_lowercase().starts_with(&stem))
            };
            let next = (last_image + 1..).find(|n| !used(*n)).expect("numbers never run out");
            let files = match written.get(src) {
                Some(files) => files.clone(),
                None => {
                    let Some(Embedded { kind, shown, vector }) =
                        media.pictures.get(src).and_then(embeds)
                    else {
                        continue;
                    };
                    last_image = next;
                    let name = format!("image{next}.{}", kind.extension());
                    parts.push((format!("ppt/media/{name}"), shown.to_vec()));
                    let vector = vector.map(|bytes| {
                        let name = format!("image{next}.svg");
                        parts.push((format!("ppt/media/{name}"), bytes.to_vec()));
                        name
                    });
                    written.entry(src.to_string()).or_insert((name, vector)).clone()
                }
            };
            slide_rels.push((format!("rIdPic{k}"), "image", format!("../media/{}", files.0)));
            if let Some(vector) = files.1 {
                slide_rels.push((format!("rIdSvg{k}"), "image", format!("../media/{vector}")));
            }
        }
        for (k, (c, xml)) in charts.into_iter().enumerate() {
            // The base may hold charts and workbooks of its own.
            let used = |n: usize| {
                let own = [
                    format!("ppt/charts/chart{n}.xml"),
                    format!("ppt/embeddings/microsoft_excel_worksheet{n}.xlsx"),
                ];
                base.parts.keys().any(|part| own.contains(&part.to_lowercase()))
            };
            chart_no = (chart_no + 1..).find(|n| !used(*n)).expect("numbers never run out");
            slide_rels.push((
                format!("rId{}", k + 3),
                "chart",
                format!("../charts/chart{chart_no}.xml"),
            ));
            parts.push((format!("ppt/charts/chart{chart_no}.xml"), xml.into_bytes()));
            add_override(&format!("ppt/charts/chart{chart_no}.xml"), "drawingml.chart+xml");
            let book = format!("Microsoft_Excel_Worksheet{chart_no}.xlsx");
            parts.push((
                format!("ppt/charts/_rels/chart{chart_no}.xml.rels"),
                rels(&[("rId1".into(), "package", format!("../embeddings/{book}"))]).into_bytes(),
            ));
            parts.push((format!("ppt/embeddings/{book}"), chart::workbook(c)?));
        }
        parts.push((format!("ppt/slides/_rels/slide{n}.xml.rels"), rels(&slide_rels).into_bytes()));

        let notes_xml = format!(
            "{DECL}<p:notes xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\"><p:cSld>{}</p:cSld>\
<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>",
            tree(&notes_shapes(slide.notes, theme))
        );
        parts.push((format!("ppt/notesSlides/notesSlide{n}.xml"), notes_xml.into_bytes()));
        add_override(
            &format!("ppt/notesSlides/notesSlide{n}.xml"),
            "presentationml.notesSlide+xml",
        );
        parts.push((
            format!("ppt/notesSlides/_rels/notesSlide{n}.xml.rels"),
            rels(&[
                ("rId1".into(), "notesMaster", "../notesMasters/notesMaster1.xml".into()),
                ("rId2".into(), "slide", format!("../slides/slide{n}.xml")),
            ])
            .into_bytes(),
        ));
    }

    for (part, kind) in [
        ("ppt/presentation.xml", "presentationml.presentation.main+xml"),
        ("ppt/notesMasters/notesMaster1.xml", "presentationml.notesMaster+xml"),
        ("ppt/theme/themeNotes.xml", "theme+xml"),
        ("ppt/presProps.xml", "presentationml.presProps+xml"),
        ("ppt/viewProps.xml", "presentationml.viewProps+xml"),
        ("docProps/app.xml", "extended-properties+xml"),
    ] {
        add_override(part, kind);
    }
    for (part, (_, kind)) in &base.parts {
        if let Some(kind) = kind {
            let _ = write!(
                overrides,
                "<Override PartName=\"/{}\" ContentType=\"{}\"/>",
                esc(part),
                esc(kind)
            );
        }
    }
    zip.add(
        "[Content_Types].xml",
        format!(
            "{DECL}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>\
<Default Extension=\"gif\" ContentType=\"image/gif\"/><Default Extension=\"svg\" ContentType=\"image/svg+xml\"/>\
<Default Extension=\"xlsx\" ContentType=\"{CT}.spreadsheetml.sheet\"/>{overrides}\
<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\
</Types>"
        )
        .as_bytes(),
    )?;
    zip.add(
        "_rels/.rels",
        format!(
            "{DECL}<Relationships xmlns=\"{NS_PKG_REL}\">\
<Relationship Id=\"rId1\" Type=\"{REL}/officeDocument\" Target=\"ppt/presentation.xml\"/>\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\
<Relationship Id=\"rId3\" Type=\"{REL}/extended-properties\" Target=\"docProps/app.xml\"/>\
</Relationships>"
        )
        .as_bytes(),
    )?;
    zip.add(
        "docProps/core.xml",
        format!(
            "{DECL}<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title>{}</cp:coreProperties>",
            esc(title),
            author.map(|a| format!("<dc:creator>{}</dc:creator>", esc(a))).unwrap_or_default()
        )
        .as_bytes(),
    )?;
    zip.add(
        "docProps/app.xml",
        format!(
            "{DECL}<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\">\
<Application>deck-canvas</Application><Slides>{}</Slides></Properties>",
            slides.len()
        )
        .as_bytes(),
    )?;

    let mut ids = String::new();
    let mut pres_rels = vec![
        ("rId2".to_string(), "notesMaster", "notesMasters/notesMaster1.xml".to_string()),
        ("rId3".to_string(), "theme", format!("/{}", esc(&base.theme))),
        ("rId4".to_string(), "presProps", "presProps.xml".to_string()),
        ("rId5".to_string(), "viewProps", "viewProps.xml".to_string()),
    ];
    for n in 1..=slides.len() {
        let _ = write!(ids, "<p:sldId id=\"{}\" r:id=\"rId{}\"/>", 255 + n, n + 10);
        pres_rels.push((format!("rId{}", n + 10), "slide", format!("slides/slide{n}.xml")));
    }
    let mut masters = String::new();
    for (i, (part, id)) in base.masters.iter().enumerate() {
        let _ = write!(masters, "<p:sldMasterId id=\"{id}\" r:id=\"rIdMaster{i}\"/>");
        pres_rels.push((format!("rIdMaster{i}"), "slideMaster", format!("/{}", esc(part))));
    }
    let slide_list =
        if ids.is_empty() { String::new() } else { format!("<p:sldIdLst>{ids}</p:sldIdLst>") };
    zip.add(
        "ppt/presentation.xml",
        format!(
            "{DECL}<p:presentation xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\" saveSubsetFonts=\"1\">\
<p:sldMasterIdLst>{masters}</p:sldMasterIdLst>\
<p:notesMasterIdLst><p:notesMasterId r:id=\"rId2\"/></p:notesMasterIdLst>{slide_list}\
<p:sldSz cx=\"{}\" cy=\"{}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>",
            emu(PAGE_W),
            emu(PAGE_H)
        )
        .as_bytes(),
    )?;
    zip.add("ppt/_rels/presentation.xml.rels", rels(&pres_rels).as_bytes())?;
    zip.add(
        "ppt/presProps.xml",
        format!(
            "{DECL}<p:presentationPr xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\"/>"
        )
        .as_bytes(),
    )?;
    zip.add(
        "ppt/viewProps.xml",
        format!(
            "{DECL}<p:viewPr xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\"><p:normalViewPr>\
<p:restoredLeft sz=\"15620\"/><p:restoredTop sz=\"94660\"/></p:normalViewPr>\
<p:gridSpacing cx=\"76200\" cy=\"76200\"/></p:viewPr>"
        )
        .as_bytes(),
    )?;
    zip.add(
        "ppt/notesMasters/notesMaster1.xml",
        format!(
            "{DECL}<p:notesMaster xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\"><p:cSld>\
<p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg>{}</p:cSld><p:clrMap {CLR_MAP}/></p:notesMaster>",
            tree(&notes_shapes(None, theme))
        )
        .as_bytes(),
    )?;
    zip.add(
        "ppt/notesMasters/_rels/notesMaster1.xml.rels",
        rels(&[("rId1".into(), "theme", "../theme/themeNotes.xml".into())]).as_bytes(),
    )?;
    zip.add("ppt/theme/themeNotes.xml", theme_xml(theme).as_bytes())?;
    for (name, (bytes, _)) in &base.parts {
        zip.add(name, bytes)?;
    }
    for (name, bytes) in parts {
        zip.add(&name, &bytes)?;
    }
    // Said once, as many charts of a deck can have it.
    if !held.is_empty() {
        let slides: Vec<String> = held.iter().map(usize::to_string).collect();
        let slides = match slides.as_slice() {
            [one] => format!("slide {one}"),
            all if all.len() > 6 => format!("{} of the slides", all.len()),
            [all @ .., last] => format!("slides {} and {last}", all.join(", ")),
            [] => unreachable!("the list is not empty"),
        };
        notes.push(format!(
            "If you change the data of a chart on {slides} in PowerPoint, set the ends of its axes \
back to automatic. They are fixed so that every number has room."
        ));
    }
    Ok(Written { bytes: zip.finish()?, notes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use deck_model::layout::{lay_out, neutral_layouts};
    use deck_model::model::Slide;
    use serde_json::json;

    fn sample() -> Vec<(String, Vec<u8>)> {
        let slide: Slide = serde_json::from_value(json!({"id":"s","layout":"exhibit","elements":[
            {"id":"t","zone":"title","type":"text","text":"A & B <title>"},
            {"id":"c","zone":"main","type":"chart","chart":"line","data":{"rows":[["Q","A","B"],["Q1",1,2]]}},
            {"id":"w","box":{"x":1.0,"y":1.0,"w":1.0,"h":0.4},"type":"chart","chart":"scatter",
             "data":{"rows":[["Q","A","B"],["Q1",2,1]]}},
            {"id":"x","box":{"x":3.0,"y":1.0,"w":1.0,"h":1.0},"type":"embed","kind":"sheet","src":"a&b.sheet"}
        ]}))
        .unwrap();
        let theme = Theme::neutral();
        let scene = lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err("none".into()));
        let slides = [
            SlideOut {
                scene: &scene,
                slide: &slide,
                number: None,
                notes: Some("Say **this**"),
                blocks: None,
                problems: None,
            },
            SlideOut {
                scene: &scene,
                slide: &slide,
                number: None,
                notes: None,
                blocks: None,
                problems: None,
            },
        ];
        let written = write(
            "Deck",
            Some("Pat & Lee"),
            &theme,
            &neutral_layouts(),
            None,
            &slides,
            crate::media::none(),
        )
        .unwrap();
        assert_eq!(written.notes.len(), 4, "{:?}", written.notes);
        assert!(written.notes[0].contains("Scatter"));
        crate::zip::tests::entries(&written.bytes)
    }

    fn resolve(from: &str, target: &str) -> String {
        let mut path: Vec<&str> = from.split('/').collect();
        path.pop(); // the _rels folder's parent holds the part
        if path.last() == Some(&"_rels") {
            path.pop();
        }
        for step in target.split('/') {
            match step {
                ".." => {
                    path.pop();
                }
                s => path.push(s),
            }
        }
        path.join("/")
    }

    #[test]
    fn words_from_the_right_run_that_way_and_a_list_keeps_its_bullets_on_the_left() {
        let theme = Theme::neutral();
        let style = deck_model::layout::role_style(&theme, "body");
        let written = |text: &str| paragraphs(&deck_model::markup::parse(text), &style, &theme);
        assert!(written("זמן ירד.").contains(" rtl=\"1\""));
        let list = written("- זמן **ירד**.");
        assert!(!list.contains("rtl="));
        assert!(list.contains("<a:t>\u{202b}זמן ") && list.contains(".\u{202c}</a:t>"));
        assert!(!written("- Time fell.").contains('\u{202b}'));
    }

    #[test]
    fn turned_words_and_merged_cells_keep_their_looks() {
        let html = "<section><table id=\"t\">\
            <tr><td rowspan=\"3\" style=\"writing-mode:sideways-lr;width:40px\">Phase</td>\
            <td colspan=\"2\" rowspan=\"2\" style=\"border-bottom:2px solid #112233;background:#abcdef\">Wide</td></tr>\
            <tr></tr><tr><td>a</td><td>b</td></tr></table>\
            <div id=\"lane\" style=\"writing-mode:sideways-lr;width:60px;height:200px\">\
            <span style=\"background:#ffee00;padding:2px 6px\">3</span> Lane <a href=\"https://files.example/Q1 plan.pdf\">plan</a></div></section>";
        let (slide, _) = deck_model::web::file::read_file("s", html.as_bytes()).unwrap();
        let theme = Theme::neutral();
        let scene = lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err("none".into()));
        let one = SlideOut {
            scene: &scene,
            slide: &slide,
            number: None,
            notes: None,
            blocks: None,
            problems: None,
        };
        let out = write(
            "Deck",
            Some("Pat & Lee"),
            &theme,
            &neutral_layouts(),
            None,
            &[one],
            crate::media::none(),
        )
        .unwrap();
        let parts = crate::zip::tests::entries(&out.bytes);
        let part = |name: &str| {
            let found = parts.iter().find(|(n, _)| n == name).unwrap();
            String::from_utf8(found.1.clone()).unwrap()
        };
        let xml = part("ppt/slides/slide1.xml");
        let table = &xml[xml.find("<a:tbl>").unwrap()..xml.find("</a:tbl>").unwrap()];
        assert!(table.split("<a:tc").nth(1).unwrap_or("").contains("rowSpan=\"3\""), "{table}");
        assert!(table.contains(" vert=\"vert270\""), "{table}");
        // What the wide cell covers says how far it reaches, and carries its fill and its last line.
        for tag in ["rowSpan=\"2\" hMerge=\"1\"", "gridSpan=\"2\" vMerge=\"1\""] {
            assert!(table.contains(&format!("<a:tc {tag}>")), "{tag}: {table}");
        }
        assert_eq!(table.matches("ABCDEF").count() + table.matches("abcdef").count(), 4, "{table}");
        // Its own cell, the two under it in its last row, and the two below that share the line.
        assert_eq!(table.matches("112233").count(), 5, "{table}");
        assert!(xml.contains("<a:xfrm rot=\"16200000\">"), "{xml}");
        let links = part("ppt/slides/_rels/slide1.xml.rels");
        assert!(links.contains("https://files.example/Q1%20plan.pdf"), "{links}");
    }

    #[test]
    fn every_relationship_and_part_is_accounted_for() {
        let parts = sample();
        let names: Vec<&str> = parts.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names[0], "[Content_Types].xml");
        let types = String::from_utf8(parts[0].1.clone()).unwrap();
        for (name, bytes) in &parts {
            let text = String::from_utf8_lossy(bytes);
            if name.ends_with(".rels") {
                for target in text.split("Target=\"").skip(1).map(|t| &t[..t.find('"').unwrap()]) {
                    let part = if name == "_rels/.rels" {
                        target.to_string()
                    } else {
                        target.strip_prefix('/').map_or_else(|| resolve(name, target), String::from)
                    };
                    assert!(names.contains(&part.as_str()), "{name} points at missing {part}");
                }
            } else if name.ends_with(".xml") && name != "[Content_Types].xml" {
                assert!(
                    types.contains(&format!("PartName=\"/{name}\"")),
                    "{name} has no content type"
                );
            }
        }
        assert_eq!(names.iter().filter(|n| n.starts_with("ppt/charts/chart")).count(), 2);
        assert_eq!(names.iter().filter(|n| n.ends_with(".xlsx")).count(), 2);
        let core = &parts.iter().find(|(n, _)| n == "docProps/core.xml").unwrap().1;
        assert!(String::from_utf8_lossy(core).contains("<dc:creator>Pat &amp; Lee</dc:creator>"));
        let slide = &parts.iter().find(|(n, _)| n == "ppt/slides/slide1.xml").unwrap().1;
        assert!(String::from_utf8_lossy(slide).contains("A &amp; B &lt;title&gt;"));
        assert!(
            String::from_utf8_lossy(slide)
                .contains("kind=\"sheet\" src=\"a&amp;b.sheet\"/></a:ext></a:extLst></p:cNvPr>")
        );
    }

    #[test]
    fn the_pack_s_layouts_are_in_the_file_and_texts_fill_them() {
        let layouts = neutral_layouts();
        let slide: Slide =
            serde_json::from_value(json!({"id":"s","layout":"exhibit-rail","elements":[
            {"id":"t","zone":"title","type":"text","text":"Claims wait"},
            {"id":"r","zone":"rail","type":"text","text":"First"},
            {"id":"r2","zone":"rail","type":"text","text":"Second"},
            {"id":"b","box":{"x":1.0,"y":1.0,"w":2.0,"h":0.4},"type":"text","text":"Free"},
            {"id":"p","zone":"main","type":"placeholder","text":"A chart"}]}))
            .unwrap();
        let theme = Theme::neutral();
        let scene = lay_out(&slide, &layouts, &theme, &|_: &str| Err(String::new()));
        let slides = [SlideOut {
            scene: &scene,
            slide: &slide,
            number: None,
            notes: None,
            blocks: None,
            problems: None,
        }];
        let written =
            write("Deck", Some("Pat & Lee"), &theme, &layouts, None, &slides, crate::media::none())
                .unwrap();
        let parts = crate::zip::tests::entries(&written.bytes);
        let part = |name: &str| {
            let found = parts.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("{name}"));
            String::from_utf8(found.1.clone()).unwrap()
        };
        let at = layouts.iter().position(|l| l.name == "exhibit-rail").unwrap();
        let layout = part(&format!("ppt/slideLayouts/slideLayout{}.xml", at + 1));
        assert!(layout.contains("<p:cSld name=\"Exhibit with rail\">"));
        assert_eq!(layout.matches("<p:ph ").count(), layouts[at].zones.len());
        assert!(
            part("ppt/slides/_rels/slide1.xml.rels")
                .contains(&format!("slideLayout{}.xml\"", at + 1))
        );
        let xml = part("ppt/slides/slide1.xml");
        assert!(xml.contains("name=\"t\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"title\"/>"));
        // One text fills the rail; the second, the free one and the gap are shapes of their own.
        let holders: Vec<&str> =
            xml.split("<p:ph ").skip(1).map(|s| &s[..s.find('>').unwrap()]).collect();
        let rail = layouts[at].zones.iter().position(|z| z.name == "rail").unwrap() + 10;
        assert_eq!(holders, ["type=\"title\"/", &format!("type=\"body\" idx=\"{rail}\"/")]);
        assert_eq!(xml.matches("txBox=\"1\"").count(), 2);
        assert_eq!(
            part("ppt/slideMasters/slideMaster1.xml").matches("<p:sldLayoutId ").count(),
            30
        );
    }

    #[test]
    fn the_same_deck_gives_the_same_bytes() {
        assert_eq!(sample(), sample());
    }
}
