//! What PowerPoint gets for the blocks other canvases draw: a chart or a table of its own where the
//! block sends its rows, and otherwise a picture of the block.

use std::collections::HashMap;
use std::sync::Arc;

use canvas_engine::Engine;
use canvas_engine::embed::{EmbedView, NativeChart};
use canvas_engine::render::Fonts;
use deck_export::chart::chart_xml;
use deck_export::media::Picture;
use deck_export::pptx::StandIn;
use deck_model::check::{self, Secret};
use deck_model::layout::{
    Item, ItemKind, PAGE_H, PAGE_W, PictureScene, Scene, Series, lay_out, number_in, says,
};
use deck_model::markup;
use deck_model::model::Rect;
use deck_model::numbers::{NumberFormat, spoken_units};
use deck_model::pack::Pack;
use deck_model::picture::Kind;
use deck_model::{Element, Slide};
use serde_json::{Value, json};

use crate::module::drawn_embeds;
use crate::raster;

/// Text sizes a table of a block is tried in, largest first, until it fits its frame.
const TABLE_SIZES: [&str; 3] = ["body-sm", "chart", "small"];

/// The blocks of one slide as PowerPoint gets them.
#[derive(Default)]
pub(crate) struct Native {
    /// The shapes that stand for each embed, by its id.
    pub blocks: HashMap<String, StandIn>,
    /// Why a block could not be drawn, by the id of its embed.
    pub problems: HashMap<String, String>,
    /// The pictures among them, by the name their shapes give.
    pub pictures: HashMap<String, Picture>,
    /// Why the deck must not be exported.
    pub leaks: Vec<String>,
}

/// Ask for every block of a slide and make it PowerPoint's own. One that nobody could draw is left
/// out, and written as a placeholder.
pub(crate) async fn native(
    engine: &Arc<Engine>,
    fonts: Fonts,
    scene: &Scene,
    pack: &Pack,
    secrets: &[Secret],
) -> Native {
    let page = Rect { x: 0.0, y: 0.0, w: PAGE_W, h: PAGE_H };
    let mut out = Native::default();
    let ends = |i: &'_ Item| match &i.kind {
        ItemKind::Connector(line) => [line.start.clone(), line.end.clone()],
        _ => [None, None],
    };
    let ends: Vec<_> = scene.leaves().flat_map(ends).flatten().collect();
    let joined: Vec<&str> = ends.iter().map(|g| g.element.as_str()).collect();
    for (item, view) in drawn_embeds(engine, scene, &page).await {
        // The engine's own notice that nobody could draw the block, and why.
        if let Some(why) = view.problem {
            out.problems.insert(item.id.clone(), why);
            continue;
        }
        let mut said = format!("{}\n{}", view.title, view.svg);
        let chart = view.native_chart.as_ref();
        for text in chart.iter().flat_map(|c| [&c.title, &c.units, &c.source]).flatten() {
            said.push('\n');
            said.push_str(text);
        }
        // As they are, since JSON writes a path or a line break another way.
        let rows = view.rows.iter().chain(chart.map(|c| &c.rows));
        for cell in rows.flatten().flatten() {
            said.push('\n');
            said.push_str(cell.as_str().unwrap_or_default());
        }
        if let Some(why) = check::leak(&said, secrets) {
            out.leaks.push(format!(
                "The embed `{}` shows {why}; change it at its source before exporting.",
                item.id
            ));
            continue;
        }
        if let Some(mut items) = shapes(item, &view, pack) {
            if joined.contains(&item.id.as_str()) {
                items.iter_mut().for_each(|i| fill(i, item));
            }
            out.blocks.insert(item.id.clone(), StandIn { items, title: view.title });
            continue;
        }
        let name = format!("{}/{}", scene.slide, item.id);
        let Some((picture, (width, height))) = picture(fonts.clone(), item, &view, &name).await
        else {
            continue;
        };
        // Whole and centred in its frame, as the canvas shows a drawing of another shape.
        let r = item.rect;
        let scale = (r.w / width).min(r.h / height);
        let (w, h) = (width * scale, height * scale);
        let rect = Rect { x: r.x + (r.w - w) / 2.0, y: r.y + (r.h - h) / 2.0, w, h };
        let image = PictureScene {
            src: name.clone(),
            alt: view.title.clone(),
            width,
            height,
            cover: false,
            room: r,
        };
        out.pictures.insert(name, picture);
        let shape = Item { kind: ItemKind::Image(image), rect, ..item.clone() };
        let block = StandIn { items: vec![shape], title: view.title };
        out.blocks.insert(item.id.clone(), block);
    }
    out
}

/// Make a table as tall as the frame it takes the place of, where connectors end at its sides.
fn fill(part: &mut Item, frame: &Item) {
    let ItemKind::Table(table) = &mut part.kind else { return };
    let more = (frame.rect.h - table.height()) / table.rows.len().max(1) as f64;
    if more > 0.0 {
        table.rows.iter_mut().for_each(|r| r.height += more);
        part.rect.h = frame.rect.h;
    }
}

/// The chart a block sends: with its units and all else it says, or as bare rows with the block's
/// title. `None` when it is a table, or says something this version does not know.
fn sent(view: &EmbedView) -> Option<NativeChart> {
    if let Some(chart) = &view.native_chart {
        let mut chart = chart.clone();
        let known = chart.other.is_empty();
        // Units and values stand beside the points of a scatter in ways ours does not draw.
        let points = matches!(chart.chart.as_str(), "scatter" | "bubble");
        let more = chart.labels || chart.units.as_ref().is_some_and(|u| !u.trim().is_empty());
        // Nothing on these writes a value while they have no labels, so the heading says the units.
        let silent = matches!(
            chart.chart.as_str(),
            "pie" | "doughnut" | "funnel" | "percentColumn" | "percentBar"
        );
        let units = chart.units.as_deref().map(str::trim).filter(|u| !u.is_empty());
        if let Some(units) = units
            && silent
            && !chart.labels
            && spoken_units(Some(units)).is_none()
        {
            let title = chart.title.as_deref().map(str::trim).filter(|t| !t.is_empty());
            chart.title = Some(match title {
                Some(title) if says(title, units) => title.into(),
                Some(title) => format!("{title} ({units})"),
                None => units.into(),
            });
        }
        return (known && !(points && more)).then_some(chart);
    }
    Some(NativeChart {
        title: Some(view.title.clone()),
        chart: view.chart.clone()?,
        rows: view.rows.clone()?,
        ..NativeChart::default()
    })
}

/// The rows of a block laid out as a chart or a table in its frame. `None` without rows, and where
/// they do not fit, are of a kind this version does not know, or would read as something else.
fn shapes(item: &Item, view: &EmbedView, pack: &Pack) -> Option<Vec<Item>> {
    let chart = sent(view);
    if chart.is_none() && (view.native_chart.is_some() || view.chart.is_some()) {
        return None;
    }
    let rows = chart.as_ref().map(|c| &c.rows).or(view.rows.as_ref()).filter(|r| !r.is_empty())?;
    // Only a picture shows what a cell that is not text or a number is.
    let plain = |v: &Value| !matches!(v, Value::Array(_) | Value::Object(_));
    rows.iter().flatten().all(plain).then_some(())?;
    let lay = |body: Value| {
        let mut element = json!({ "id": item.id, "box": item.rect });
        element.as_object_mut()?.extend(body.as_object()?.clone());
        let element: Element = serde_json::from_value(element).ok()?;
        let mut slide: Slide =
            serde_json::from_value(json!({ "id": "s", "layout": "blank", "elements": [] })).ok()?;
        slide.elements.push(element);
        let nothing = |_: &str| Err(String::new());
        let scene = lay_out(&slide, &pack.layouts, &pack.theme, &nothing);
        // A note says that something was left out, which the picture still shows.
        scene.notes.is_empty().then_some(scene.items)
    };
    if let Some(sent) = &chart {
        let chart = &sent.chart;
        // The names along the axis and of the series are text, such as the year 2026.
        let mut named = rows.clone();
        for (r, row) in named.iter_mut().enumerate() {
            for cell in row.iter_mut().take(if r == 0 { usize::MAX } else { 1 }) {
                *cell = json!(word(cell, 0));
            }
        }
        let mut body = json!({
            "type": "chart", "chart": chart, "data": { "rows": named }, "labels": sent.labels
        });
        for (field, said) in
            [("exhibit", &sent.title), ("units", &sent.units), ("source", &sent.source)]
        {
            if let Some(said) = said.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                literal(said).then_some(())?;
                body[field] = json!(said);
            }
        }
        // A cell that is not a number would be a gap.
        let number = |v: &Value| match v {
            Value::String(s) => {
                let s = s.trim();
                s.is_empty()
                    || (s.eq_ignore_ascii_case("total") && chart == "waterfall")
                    || number_in(s).is_some_and(f64::is_finite)
            }
            Value::Number(_) | Value::Null => true,
            _ => false,
        };
        let name = |v: Option<&Value>| v.and_then(Value::as_str).is_none_or(literal);
        rows.iter()
            .enumerate()
            .all(|(r, row)| match r {
                0 => row.iter().all(|v| name(Some(v))),
                _ => name(row.first()) && row.iter().skip(1).all(number),
            })
            .then_some(())?;
        let mut items = lay(body)?;
        for part in &mut items {
            if let ItemKind::Chart(c) = &mut part.kind {
                c.values = true;
            }
        }
        let writes = |i: &Item| match &i.kind {
            ItemKind::Chart(c) => {
                let drawn = |s: &Series| s.values.iter().any(Option::is_some);
                c.drawn().iter().all(drawn)
                    && c.drawn().len() == c.series.len()
                    && chart_xml(c, &pack.theme, &i.rect).is_some()
            }
            _ => false,
        };
        // Its title has one line over the plot, and its source one under it.
        let fits = |i: &Item| match &i.kind {
            ItemKind::Text { paragraphs, style } => {
                check::lines_over(paragraphs, i.rect.w, i.rect.h, style.set()) == 0
            }
            _ => true,
        };
        return (items.iter().any(writes) && items.iter().all(fits)).then_some(items);
    }
    let rows = words(rows);
    rows.iter().flatten().all(|cell| literal(cell)).then_some(())?;
    TABLE_SIZES.into_iter().find_map(|size| {
        let items = lay(json!({ "type": "table", "rows": rows, "style": { "size": size } }))?;
        let fits = |i: &Item| match &i.kind {
            ItemKind::Table(table) => table.height() <= item.rect.h + 0.01 && !table.breaks_words(),
            _ => false,
        };
        items.iter().any(fits).then_some(items)
    })
}

/// Whether the light markup shows a text as it is, with nothing in it taken for a mark.
fn literal(text: &str) -> bool {
    let read = markup::parse(text);
    !text.contains("{{fact:") && read.iter().all(|p| p.bullet == 0) && markup::plain(text) == text
}

/// The decimals a number is written with: a number typed with up to four keeps them, such as a
/// rate, and a worked out one is rounded.
fn decimals(v: f64) -> usize {
    let exact = (0..=4).find(|d| {
        let whole = v * 10f64.powi(*d);
        (whole - whole.round()).abs() < 1e-7
    });
    exact.map_or_else(|| NumberFormat::of([v], None).decimals, |d| d as usize)
}

/// A cell as text. A number has no commas, as it may be a year or an order's; a block that wants
/// them sends text.
fn word(value: &Value, least: usize) -> String {
    match (value, value.as_f64()) {
        (Value::Null, _) => String::new(),
        (Value::String(s), _) => s.clone(),
        (_, Some(v)) => {
            let decimals = decimals(v).max(least);
            NumberFormat { decimals, plain: true, ..NumberFormat::default() }.text(v)
        }
        _ => value.to_string(),
    }
}

/// The cells of a table as text, the numbers of a column that need few decimals written alike.
fn words(rows: &[Vec<Value>]) -> Vec<Vec<String>> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let least: Vec<usize> = (0..columns)
        .map(|c| {
            let numbers = rows.iter().skip(1).filter_map(|r| r.get(c)?.as_f64());
            numbers.map(decimals).max().filter(|most| *most <= 2).unwrap_or(0)
        })
        .collect();
    rows.iter()
        .enumerate()
        .map(|(r, row)| {
            let cell = |c: usize| row.get(c).map(|v| word(v, if r == 0 { 0 } else { least[c] }));
            (0..columns).map(|c| cell(c).unwrap_or_default()).collect()
        })
        .collect()
}

/// The block as a PNG for print, as PowerPoint draws only simple SVG faithfully, and its size.
async fn picture(
    fonts: Fonts,
    item: &Item,
    view: &EmbedView,
    name: &str,
) -> Option<(Picture, (f64, f64))> {
    let clean = deck_export::embed::clean(&view.svg, name)?;
    let size = (clean.width, clean.height);
    let scale = (item.rect.w / size.0).min(item.rect.h / size.1) * 220.0;
    let bytes =
        tokio::task::spawn_blocking(move || raster::svg_png(clean.svg.as_bytes(), scale, &fonts))
            .await
            .ok()??;
    Some((Picture::File { kind: Kind::Png, bytes, png: None }, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(h: f64) -> Item {
        let slide = serde_json::from_value(json!({"id":"s","layout":"blank","elements":[
            {"id":"e","box":{"x":1.0,"y":1.0,"w":6.0,"h":h},"type":"embed","kind":"sheet","src":"a.sheet"}
        ]}))
        .unwrap();
        let pack = Pack::neutral();
        lay_out(&slide, &pack.layouts, &pack.theme, &|_: &str| Err(String::new())).items.remove(0)
    }

    fn view(chart: Option<&str>) -> EmbedView {
        let rows = json!([["Quarter", "Hours", "Year"], ["Q1", 1250, 2026], ["Q2", 900.5, 2027]]);
        EmbedView {
            title: "Hours per quarter".into(),
            rows: serde_json::from_value(rows).unwrap(),
            chart: chart.map(String::from),
            ..EmbedView::default()
        }
    }

    #[test]
    fn rows_become_a_chart_or_a_table_that_fits() {
        let pack = Pack::neutral();
        let chart = shapes(&item(3.0), &view(Some("line")), pack).unwrap();
        assert!(chart.iter().any(|i| i.id == "e" && matches!(i.kind, ItemKind::Chart(_))));
        assert!(chart.iter().any(|i| i.id == "e#exhibit"));
        let table = shapes(&item(3.0), &view(None), pack).unwrap();
        assert!(matches!(table[0].kind, ItemKind::Table(_)));

        // A picture shows a kind of chart from a newer canvas, and a table too long for its frame.
        assert!(shapes(&item(3.0), &view(Some("radar")), pack).is_none());
        assert!(shapes(&item(0.4), &view(None), pack).is_none());
        assert!(shapes(&item(3.0), &EmbedView::default(), pack).is_none());
        // So it does where the native one would say or show something else.
        let with = |rows: Value, chart: Option<&str>| EmbedView {
            rows: serde_json::from_value(rows).unwrap(),
            ..view(chart)
        };
        let text = json!([["Quarter", "Cost"], ["Q1", "$1,250"], ["Q2", "$1,900"]]);
        assert!(shapes(&item(3.0), &with(text.clone(), Some("column")), pack).is_none());
        assert!(shapes(&item(3.0), &with(text, None), pack).is_some());
        let partly = json!([["Quarter", "Cost"], ["Q1", 1250], ["Q2", "$1,900"]]);
        assert!(shapes(&item(3.0), &with(partly, Some("column")), pack).is_none());
        let citing = json!([["Item"], ["{{fact:cost}}"]]);
        assert!(shapes(&item(3.0), &with(citing, None), pack).is_none());
        // A chart too short for its title.
        assert!(shapes(&item(1.2), &view(Some("line")), pack).is_none());
        // More than one ring, a title of two lines, and cells that are neither text nor numbers.
        let rings = json!([["Team", "Now", "Then"], ["A", 1, 2], ["B", 3, 4]]);
        assert!(shapes(&item(3.0), &with(rings, Some("doughnut")), pack).is_none());
        let title = "Revenue by region and product line ".repeat(4);
        let long = EmbedView { title, ..view(Some("line")) };
        assert!(shapes(&item(3.0), &long, pack).is_none());
        for odd in [json!({"text":"/home/pat"}), json!([1])] {
            let rows = json!([["Item"], [odd]]);
            assert!(shapes(&item(3.0), &with(rows, None), pack).is_none());
        }
        let done = json!([["Step", "Done"], ["A", 3], ["B", true]]);
        assert!(shapes(&item(3.0), &with(done, Some("column")), pack).is_none());
        let years = json!([["Year", "Hours"], [2026.0, 1250.0], [2027.0, 1900.0]]);
        let chart = shapes(&item(3.0), &with(years, Some("column")), pack).unwrap();
        let years = chart.iter().find_map(|i| match &i.kind {
            ItemKind::Chart(c) => Some(&c.categories),
            _ => None,
        });
        assert_eq!(years.unwrap(), &["2026", "2027"]);
        let marked = json!([["Item"], ["- Travel"]]);
        assert!(shapes(&item(3.0), &with(marked, None), pack).is_none());
        let wide = json!([vec!["1,250,000,000"; 14], vec!["1,250,000,000"; 14]]);
        assert!(shapes(&item(3.0), &with(wide, None), pack).is_none());
    }

    #[test]
    fn a_chart_with_units_is_native_when_all_it_says_can_be_drawn() {
        let pack = Pack::neutral();
        let sent = |more: Value| {
            let mut chart = json!({"title":"Revenue by year","chart":"column","units":"$k",
                "labels":true,"source":"Finance model","rows":[["","Revenue"],["2027",1200],["2028",null]]});
            chart.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let view =
                json!({"svg":"","title":"Column chart of revenue","live":[],"nativeChart":chart});
            serde_json::from_value::<EmbedView>(view).unwrap()
        };
        let drawn = |more: Value| shapes(&item(3.0), &sent(more), pack);
        let text = |items: &[Item], id: &str| {
            items.iter().find(|i| i.id == id).map(|i| match &i.kind {
                ItemKind::Text { paragraphs, .. } => paragraphs[0].plain(),
                _ => panic!("{id}"),
            })
        };
        let chart = |items: &[Item]| {
            let xml = items.iter().find_map(|i| match &i.kind {
                ItemKind::Chart(c) => chart_xml(c, &pack.theme, &i.rect),
                _ => None,
            });
            xml.unwrap().xml
        };
        let items = drawn(json!({})).unwrap();
        assert_eq!(text(&items, "e#exhibit").as_deref(), Some("Revenue by year"));
        assert_eq!(text(&items, "e#source").as_deref(), Some("Source: Finance model"));
        assert!(chart(&items).contains("formatCode=\"&quot;$&quot;#,##0&quot;k&quot;\""));
        // Without a heading of its own it gets none from the words that describe the picture.
        let items = drawn(json!({"title":null})).unwrap();
        assert_eq!(text(&items, "e#exhibit"), None);
        let items = drawn(json!({"units":"hours"})).unwrap();
        assert_eq!(text(&items, "e#exhibit").as_deref(), Some("Revenue by year (hours)"));
        // The labels of a pie are its values, as those of every other kind.
        let pie = chart(&drawn(json!({"chart":"pie","units":"%"})).unwrap());
        assert!(pie.contains("0&quot;%&quot;") && !pie.contains("<c:showPercent val=\"1\"/>"));
        // Without labels nothing on a pie carries the units, so its heading does.
        let bare = json!({"chart":"pie","labels":false});
        let items = drawn(bare).unwrap();
        assert_eq!(text(&items, "e#exhibit").as_deref(), Some("Revenue by year ($k)"));
        let items = drawn(json!({"chart":"pie","labels":false,"title":null})).unwrap();
        assert_eq!(text(&items, "e#exhibit").as_deref(), Some("$k"));
        // A letter in a word of the heading does not say the units; the units in it do.
        let heading = |title: &str, units: &str| {
            let more = json!({"chart":"pie","labels":false,"title":title,"units":units});
            text(&drawn(more).unwrap(), "e#exhibit").unwrap()
        };
        assert_eq!(heading("Claims by team", "m"), "Claims by team (m)");
        assert_eq!(heading("Revenue, $m", "$m"), "Revenue, $m");

        // A picture shows what this version does not know or would leave out.
        let points = json!([["", "Cost", "Gain"], ["A", 1, 2], ["B", 3, 4]]);
        for more in [
            json!({"trend":"linear"}),
            json!({"chart":"radar"}),
            json!({"chart":"scatter","rows":points,"labels":false}),
            json!({"chart":"scatter","rows":points,"units":null}),
            json!({"source":"{{fact:cost}}"}),
            json!({"units":"**big**"}),
            json!({"rows":[]}),
            json!({"source":"Finance model, second version of the year ".repeat(12)}),
        ] {
            assert!(drawn(more.clone()).is_none(), "{more}");
        }
        let plain = json!({"chart":"scatter","rows":points,"units":null,"labels":false});
        assert!(drawn(plain).is_some());
        // The rows beside a chart that is not understood do not stand for it.
        let mut both = sent(json!({"trend":"linear"}));
        both.rows = view(None).rows;
        assert!(shapes(&item(3.0), &both, pack).is_none());
    }

    #[test]
    fn numbers_in_a_table_are_written_alike() {
        let said = words(&view(None).rows.unwrap());
        assert_eq!(said[1], ["Q1", "1250.0", "2026"]);
        assert_eq!(said[2], ["Q2", "900.5", "2027"]);
        let rows = json!([
            [2026.0, "Rate"],
            [2027.0, 1250.0],
            [2028.0, 0.004],
            [2029.0, 1250.0 / 3.0],
            [2030.0, 1.0837]
        ]);
        let said = words(&serde_json::from_value::<Vec<Vec<Value>>>(rows).unwrap());
        assert_eq!(
            said,
            [
                ["2026", "Rate"],
                ["2027", "1250"],
                ["2028", "0.004"],
                ["2029", "416.67"],
                ["2030", "1.0837"]
            ]
        );
    }
}
