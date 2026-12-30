//! The pack's layouts in a PowerPoint file: a slide master, a layout for each of the pack's with a
//! placeholder in each zone, and which text of a slide fills which. A person who adds a slide in
//! PowerPoint then gets the pack's own layouts, and outline view and screen readers find the titles.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

use deck_model::fit::bullet_step;
use deck_model::layout::{Layout, TextStyle, Theme, Zone, named, role_style};
use deck_model::model::{Body, Rect, Slide};
use deck_model::web::file::PAGE;

use crate::pptx::{
    CLR_MAP, CT, NS_A, NS_P, NS_R, body_pr, emu, line_spacing, points, rels, solid, theme_xml,
    tree, xfrm,
};
use crate::pptx_template::Base;
use crate::xml::{DECL, esc};

/// The zone that holds a slide's title.
const TITLE: &str = "title";

/// The placeholder of a zone: PowerPoint's own for the title, and by number for the others.
fn holder(layout: &Layout, zone: &str) -> Option<String> {
    let at = layout.zones.iter().position(|z| z.name == zone)?;
    Some(match zone {
        TITLE => "<p:ph type=\"title\"/>".into(),
        // PowerPoint keeps the numbers below 10 for the placeholders of a master.
        _ => format!("<p:ph type=\"body\" idx=\"{}\"/>", at + 10),
    })
}

/// For a slide that arranges itself: the layout with a title that it is on in PowerPoint, and the text
/// that is its title there.
pub(crate) fn titled<'a>(
    layouts: &'a [Layout],
    slide: &Slide,
) -> Option<(&'a Layout, Option<String>)> {
    let layout = (slide.layout == PAGE)
        .then(|| layouts.iter().find(|l| l.name == "title-only" && l.zone(TITLE).is_some()))??;
    let title = slide.all_elements().find(|e| e.is_title() && matches!(e.body, Body::Text { .. }));
    Some((layout, title.map(|e| e.id.clone())))
}

/// The part of the layout a slide goes on, and the placeholder each of its texts fills, by element
/// id. A placeholder is filled once, so of several texts in a zone the first one gets it.
pub(crate) fn place(layouts: &[Layout], slide: &Slide) -> (String, HashMap<String, String>) {
    let titled = titled(layouts, slide);
    let layout = titled.as_ref().map(|(l, _)| *l).or_else(|| named(layouts, &slide.layout));
    if let Some((layout, title)) = titled {
        let at = layouts.iter().position(|x| x.name == layout.name).unwrap_or(0);
        let own = title.and_then(|id| Some((id, holder(layout, TITLE)?)));
        return (layout_part(at), own.into_iter().collect());
    }
    let at = layout.and_then(|l| layouts.iter().position(|x| x.name == l.name)).unwrap_or(0);
    let mut filled = HashSet::new();
    let texts = slide.elements.iter().filter(|e| matches!(e.body, Body::Text { .. }));
    let holders = texts.filter_map(|e| {
        let zone = e.place.zone()?;
        let holder = holder(layout?, zone)?;
        filled.insert(zone).then(|| (e.id.clone(), holder))
    });
    (layout_part(at), holders.collect())
}

fn layout_part(at: usize) -> String {
    format!("ppt/slideLayouts/slideLayout{}.xml", at + 1)
}

const MASTER: &str = "ppt/slideMasters/slideMaster1.xml";
const THEME: &str = "ppt/theme/theme1.xml";
/// The number of the master; its layouts have the ones after it.
const MASTER_ID: u32 = 1 << 31;

/// A master, a theme and the pack's layouts, written from the pack.
pub(crate) fn base(layouts: &[Layout], theme: &Theme) -> Base {
    let blank = [Layout {
        name: "blank".into(),
        label: "Blank".into(),
        purpose: String::new(),
        plain: true,
        zones: Vec::new(),
    }];
    let layouts = if layouts.is_empty() { &blank } else { layouts };
    let mut parts = BTreeMap::new();
    let mut add = |name: &str, text: String, kind: Option<&str>| {
        parts
            .insert(name.to_string(), (text.into_bytes(), kind.map(|kind| format!("{CT}.{kind}"))));
    };
    let mut ids = String::new();
    let mut master_rels = vec![("rId1".to_string(), "theme", format!("/{THEME}"))];
    let spaces = format!("xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\"");
    for (id, (at, layout)) in (MASTER_ID + 1..).zip(layouts.iter().enumerate()) {
        let (n, part) = (at + 1, layout_part(at));
        let _ = write!(ids, "<p:sldLayoutId id=\"{id}\" r:id=\"rId{}\"/>", n + 1);
        master_rels.push((format!("rId{}", n + 1), "slideLayout", format!("/{part}")));
        let text = format!(
            "{DECL}<p:sldLayout {spaces} preserve=\"1\" userDrawn=\"1\"><p:cSld name=\"{}\">{}</p:cSld>\
<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>",
            esc(&layout.label),
            tree(&layout_shapes(layout, theme))
        );
        add(&part, text, Some("presentationml.slideLayout+xml"));
        let up = rels(&[("rId1".into(), "slideMaster", format!("/{MASTER}"))]);
        add(&format!("ppt/slideLayouts/_rels/slideLayout{n}.xml.rels"), up, None);
    }
    let master = format!(
        "{DECL}<p:sldMaster {spaces}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg>\
{}</p:cSld><p:clrMap {CLR_MAP}/><p:sldLayoutIdLst>{ids}</p:sldLayoutIdLst>{}</p:sldMaster>",
        tree(&master_shapes(layouts, theme)),
        master_styles(theme)
    );
    add(MASTER, master, Some("presentationml.slideMaster+xml"));
    add("ppt/slideMasters/_rels/slideMaster1.xml.rels", rels(&master_rels), None);
    add(THEME, theme_xml(theme), Some("theme+xml"));
    Base { parts, masters: vec![(MASTER.into(), MASTER_ID)], theme: THEME.into() }
}

/// The style of each level of text: the first plain, the ones under it with bullets.
fn levels(style: &TextStyle) -> String {
    let algn = match style.align.as_str() {
        "center" => "ctr",
        "right" => "r",
        _ => "l",
    };
    let (font, spacing) = (esc(&style.font), line_spacing(&style.font));
    let mut out = String::new();
    for level in 1..=5u32 {
        let (margin, bullet) = if level == 1 {
            ("marL=\"0\" indent=\"0\"".to_string(), "<a:buNone/>")
        } else {
            let step = emu(bullet_step(style.size));
            (
                format!("marL=\"{}\" indent=\"-{step}\"", step * i64::from(level - 1)),
                "<a:buFont typeface=\"Arial\"/><a:buChar char=\"&#8226;\"/>",
            )
        };
        let _ = write!(
            out,
            "<a:lvl{level}pPr {margin} algn=\"{algn}\">{spacing}<a:spcBef><a:spcPts val=\"{}\"/></a:spcBef>{bullet}\
<a:defRPr sz=\"{}\" b=\"{}\">{}<a:latin typeface=\"{font}\"/><a:cs typeface=\"{font}\"/></a:defRPr></a:lvl{level}pPr>",
            if level == 1 { 0 } else { 300 },
            points(style.size),
            u8::from(style.bold),
            solid(&style.color),
        );
    }
    out
}

/// A placeholder with what it asks for.
fn shape(id: usize, name: &str, holder: &str, rect: &Rect, style: &TextStyle) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
<p:nvPr>{holder}</p:nvPr></p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
<p:txBody>{}<a:lstStyle>{}</a:lstStyle><a:p><a:r><a:rPr lang=\"en-US\"/><a:t>{name}</a:t></a:r></a:p></p:txBody></p:sp>",
        xfrm(rect, "a:xfrm"),
        body_pr(style, 0.0),
        levels(style),
        name = esc(name),
    )
}

/// A zone's name as people read it.
fn words(zone: &Zone) -> String {
    let mut text = zone.name.replace('-', " ");
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

/// The placeholders of a layout.
fn layout_shapes(layout: &Layout, theme: &Theme) -> String {
    let zones = layout.zones.iter().enumerate();
    zones
        .filter_map(|(i, zone)| {
            let style = role_style(theme, &zone.role);
            Some(shape(i + 2, &words(zone), &holder(layout, &zone.name)?, &zone.rect, &style))
        })
        .collect()
}

/// The master's title and text, where the first layout with both has them.
fn master_shapes(layouts: &[Layout], theme: &Theme) -> String {
    let both = layouts.iter().find_map(|l| Some((l.zone(TITLE)?.rect, l.zone("main")?.rect)));
    let (title, main) = both.unwrap_or((
        Rect { x: 0.6, y: 0.45, w: 12.13, h: 0.9 },
        Rect { x: 0.6, y: 1.55, w: 12.13, h: 5.2 },
    ));
    let style = |role| role_style(theme, role);
    shape(2, "Title", "<p:ph type=\"title\"/>", &title, &style("title"))
        + &shape(3, "Text", "<p:ph type=\"body\" idx=\"1\"/>", &main, &style("body"))
}

/// How text looks where a layout does not say.
fn master_styles(theme: &Theme) -> String {
    let body = levels(&role_style(theme, "body"));
    format!(
        "<p:txStyles><p:titleStyle>{}</p:titleStyle><p:bodyStyle>{body}</p:bodyStyle>\
<p:otherStyle>{body}</p:otherStyle></p:txStyles>",
        levels(&role_style(theme, "title"))
    )
}
