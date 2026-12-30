//! The data of a chart in a Word or PowerPoint file, from the copy the chart part keeps of it.

use roxmltree::Node;

use crate::format::{self, Look};
use crate::outline::{Chart, line};
use crate::package::{Package, all, attr, child, is, on, parse};
use crate::sheet::{Cell, MAX_COLUMNS, MAX_ROWS, Sheet};
use crate::workbook::numbered;

/// Points by their place, with text or numbers in them.
type Points = Vec<(usize, Cell)>;

/// Read the chart in a part, in either of the two forms Office has for them.
pub fn read(package: &Package, part: &str) -> Result<Chart, String> {
    let text = package.xml(part)?;
    let doc = parse(&text)?;
    let root = doc.root_element();
    let from_1904 = on(child(root, "date1904").map(|d| d.attribute("val").unwrap_or("1")));
    let title = child(root, "chart").and_then(|c| child(c, "title"));
    let title = title.map(|t| {
        // A word may be split over runs; only paragraphs stand apart.
        let runs = |p| all(p, "t").filter_map(|t: Node| t.text()).collect::<String>();
        let words = all(t, "p").map(runs);
        let cell = all(t, "v").filter_map(|v| v.text()).map(str::to_string);
        let words: Vec<String> = words.collect();
        // A title taken from a cell has no text of its own, only a copy of the cell's.
        match line(&words.join(" ")) {
            text if text.is_empty() => line(&cell.collect::<Vec<_>>().join(" ")),
            text => text,
        }
    });
    let (kind, sheet) = match child(root, "chartData") {
        Some(data) => newer(root, data, from_1904),
        None => usual(root, from_1904),
    };
    Ok(Chart { kind, title: title.unwrap_or_default(), sheet })
}

/// The points under a node, each number as its own format or the list's shows it.
fn points(node: Node, from_1904: bool) -> Points {
    let code = child(node, "formatCode").and_then(|f| f.text()).or(node.attribute("formatCode"));
    let number =
        is(node, "numCache") || is(node, "numLit") || node.attribute("formatCode").is_some();
    let shared = code.map_or(Look::Plain, format::read);
    node.children()
        .filter(|p| is(*p, "pt"))
        .filter_map(|p| {
            let at = p.attribute("idx")?.parse().ok().filter(|at| *at < MAX_ROWS - 1)?;
            let text = child(p, "v").unwrap_or(p).text()?;
            let look = p.attribute("formatCode").map_or(shared, format::read);
            let cell = match text.trim().parse::<f64>() {
                Ok(n) if number && n.is_finite() => numbered(n, look, from_1904),
                _ if number => return None,
                _ => Cell::Text(text.to_string()),
            };
            Some((at, cell))
        })
        .collect()
}

/// Categories of several levels as one text each: `2026 Jan`. The first level is the innermost:
/// months, under the years of the next.
fn joined(node: Node, from_1904: bool) -> Points {
    let levels = node.children().filter(|l| is(*l, "lvl"));
    let mut levels: Vec<Points> = levels.map(|l| points(l, from_1904)).collect();
    if levels.len() < 2 {
        return levels.pop().unwrap_or_default();
    }
    for level in &mut levels {
        level.sort_by_key(|p| p.0);
    }
    let inner = levels.remove(0);
    let whole = |(at, cell): (usize, Cell)| {
        // An outer name covers every place until the next one.
        let covers = |l: &Points| {
            let after = l.partition_point(|p| p.0 <= at);
            Some(l.get(after.checked_sub(1)?)?.1.shown())
        };
        let mut words: Vec<String> = levels.iter().rev().filter_map(covers).collect();
        words.push(cell.shown());
        (at, Cell::Text(line(&words.join(" "))))
    };
    inner.into_iter().map(whole).collect()
}

/// The name of a series, short enough to repeat beside each of its points.
fn series_name(series: Node, n: usize) -> String {
    let words = child(series, "tx").map(|t| {
        let words: Vec<&str> = all(t, "v").filter_map(|v| v.text()).collect();
        line(&words.join(" ")).chars().take(200).collect::<String>()
    });
    words.filter(|w| !w.is_empty()).unwrap_or_else(|| format!("Series {n}"))
}

/// A header row and a first column are what makes the rest readable: categories that are missing
/// are counted from 1.
fn count_categories(sheet: &mut Sheet) {
    let last = sheet.cells.keys().map(|k| k.0).max().unwrap_or(0);
    if !sheet.cells.keys().any(|k| k.1 == 0) {
        let rows: std::collections::BTreeSet<usize> =
            sheet.cells.keys().map(|k| k.0).filter(|r| (1..=last).contains(r)).collect();
        for row in rows {
            sheet.cells.insert((row, 0), Cell::Number(row as f64));
        }
    }
}

/// The values of one side of a series, such as its `cat` or `val`.
fn side(series: Node, name: &str, from_1904: bool) -> Points {
    let Some(node) = child(series, name) else { return Vec::new() };
    if let Some(levels) = node.descendants().find(|n| is(*n, "multiLvlStrCache")) {
        return joined(levels, from_1904);
    }
    let lists = ["strCache", "numCache", "strLit", "numLit"];
    let list = node.descendants().find(|n| lists.iter().any(|name| is(*n, name)));
    list.map(|l| points(l, from_1904)).unwrap_or_default()
}

fn put(sheet: &mut Sheet, column: usize, first: usize, points: Points) {
    for (at, cell) in points {
        if column < MAX_COLUMNS && first + at < MAX_ROWS {
            sheet.cells.insert((first + at, column), cell);
        }
    }
}

fn text(sheet: &mut Sheet, at: (usize, usize), words: &str) {
    if !words.is_empty() && at.1 < MAX_COLUMNS {
        sheet.cells.insert(at, Cell::Text(words.into()));
    }
}

/// Every chart type but the ones added in 2016: series with a copy of their cells.
fn usual(root: Node, from_1904: bool) -> (String, Sheet) {
    let mut kinds: Vec<&str> = Vec::new();
    let mut sheet = Sheet::default();
    let plots = child(root, "chart").and_then(|c| child(c, "plotArea"));
    let mut column = 0;
    let mut categories = false;
    let mut scatters = Vec::new();
    for plot in plots.into_iter().flat_map(|p| p.children()) {
        let Some(kind) = plot.tag_name().name().strip_suffix("Chart") else { continue };
        let upright = child(plot, "barDir").and_then(|d| d.attribute("val")) == Some("col");
        let kind = if upright { "column" } else { kind };
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
        for series in plot.children().filter(|n| is(*n, "ser")) {
            let name = series_name(series, column + scatters.len() + 1);
            if child(series, "yVal").is_some() {
                scatters.push((
                    name,
                    ["xVal", "yVal", "bubbleSize"].map(|s| side(series, s, from_1904)),
                ));
                continue;
            }
            // The first series that has categories names them for all.
            if !categories {
                let names = side(series, "cat", from_1904);
                categories = !names.is_empty();
                put(&mut sheet, 0, 1, names);
            }
            column += 1;
            text(&mut sheet, (0, column), &name);
            put(&mut sheet, column, 1, side(series, "val", from_1904));
        }
    }
    count_categories(&mut sheet);
    // Points with two measures: a row each, named for their series, beside any other series.
    let first = if column > 0 { column + 1 } else { 0 };
    let sized = scatters.iter().any(|s| !s.1[2].is_empty());
    let headers = ["Series", "X", "Y", "Size"];
    for (c, words) in headers.iter().enumerate().take(if sized { 4 } else { 3 }) {
        if !scatters.is_empty() {
            text(&mut sheet, (0, first + c), words);
        }
    }
    let mut row = 1;
    for (name, sides) in scatters {
        let mut places: Vec<usize> = sides.iter().flatten().map(|p| p.0).collect();
        places.sort_unstable();
        places.dedup();
        // Places with no point take no row.
        let at = |place: usize| places.partition_point(|p| *p < place);
        for n in 0..places.len() {
            if row + n < MAX_ROWS {
                text(&mut sheet, (row + n, first), &name);
            }
        }
        for (c, points) in sides.into_iter().enumerate() {
            let points = points.into_iter().map(|(place, cell)| (at(place), cell)).collect();
            put(&mut sheet, first + c + 1, row, points);
        }
        row += places.len();
    }
    (kinds.join(" and "), sheet)
}

/// Waterfalls, funnels, treemaps and the other types added in 2016.
fn newer(root: Node, data: Node, from_1904: bool) -> (String, Sheet) {
    let mut sheet = Sheet::default();
    let mut kind = String::new();
    for (i, series) in all(root, "series").enumerate() {
        if i == 0 {
            kind = series.attribute("layoutId").unwrap_or_default().to_lowercase();
        }
        let id = child(series, "dataId").and_then(|d| d.attribute("val"));
        let Some(rows) = data.children().find(|d| is(*d, "data") && attr(*d, "id") == id) else {
            continue;
        };
        for list in rows.children().filter(|n| n.is_element()) {
            let Some(level) = child(list, "lvl") else { continue };
            match (is(list, "numDim"), i) {
                (true, _) => {
                    text(&mut sheet, (0, i + 1), &series_name(series, i + 1));
                    let cells = level.children().filter(|p| is(*p, "pt")).filter_map(|p| {
                        let at =
                            p.attribute("idx")?.parse().ok().filter(|at| *at < MAX_ROWS - 1)?;
                        let n: f64 = p.text()?.trim().parse().ok()?;
                        let look = level.attribute("formatCode").map_or(Look::Plain, format::read);
                        n.is_finite().then(|| (at, numbered(n, look, from_1904)))
                    });
                    put(&mut sheet, i + 1, 1, cells.collect());
                }
                // Its other lists of text are for colours and the like.
                (false, 0) if list.attribute("type") == Some("cat") => {
                    put(&mut sheet, 0, 1, joined(list, from_1904))
                }
                _ => {}
            }
        }
    }
    count_categories(&mut sheet);
    (kind, sheet)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(xml: &str) -> (String, String, String) {
        let mut zip = deck_export::zip::Zip::new();
        zip.add("c.xml", xml.as_bytes()).unwrap();
        let bytes = zip.finish().unwrap();
        let chart = read(&Package::open(&bytes).unwrap(), "c.xml").unwrap();
        let grid = chart.sheet.grid(None, false, (99, 99));
        (chart.kind, chart.title, grid.map(|g| g.csv(Cell::shown)).unwrap_or_default())
    }

    fn list(name: &str, code: &str, values: &[&str]) -> String {
        let points = values.iter().enumerate().filter(|v| !v.1.is_empty());
        let points = points.map(|(i, v)| format!("<pt idx=\"{i}\"><v>{v}</v></pt>"));
        format!("<{name}><formatCode>{code}</formatCode>{}</{name}>", points.collect::<String>())
    }

    #[test]
    fn series_read_as_the_rows_of_their_sheet() {
        let ser = |name: &str, code: &str, values: &[&str]| {
            format!(
                "<ser><tx><strRef><strCache><pt idx=\"0\"><v>{name}</v></pt></strCache></strRef></tx><cat>{}</cat><val>{}</val></ser>",
                list("strCache", "", &["Q1", "Q2"]),
                list("numCache", code, values)
            )
        };
        let xml = format!(
            "<chartSpace><chart><title><tx><rich><p><r><t>Ho</t></r><r><t>urs</t></r></p></rich></tx></title><plotArea>\
<barChart><barDir val=\"col\"/>{}</barChart><lineChart>{}</lineChart></plotArea></chart></chartSpace>",
            ser("Hours", "General", &["1240.5", ""]),
            ser("Share", "0%", &["0.1", "0.125"])
        );
        assert_eq!(
            chart(&xml),
            (
                "column and line".into(),
                "Hours".into(),
                ",Hours,Share\nQ1,1240.5,10%\nQ2,,12.5%\n".into()
            )
        );
        let xml = "<chartSpace><chart><plotArea><barChart><ser><cat><multiLvlStrRef><multiLvlStrCache>\
<lvl><pt idx=\"0\"><v>Jan</v></pt><pt idx=\"1\"><v>Feb</v></pt></lvl><lvl><pt idx=\"0\"><v>2026</v></pt></lvl>\
</multiLvlStrCache></multiLvlStrRef></cat><val><numLit><pt idx=\"0\"><v>1</v></pt><pt idx=\"1\"><v>2</v></pt></numLit></val></ser></barChart></plotArea></chart></chartSpace>";
        assert_eq!(chart(xml).2, ",Series 1\n2026 Jan,1\n2026 Feb,2\n");
    }

    #[test]
    fn categories_may_come_with_a_later_series() {
        let xml = format!(
            "<chartSpace><chart><plotArea><barChart><ser><val>{0}</val></ser><ser><cat>{1}</cat><val>{0}</val></ser></barChart></plotArea></chart></chartSpace>",
            list("numCache", "General", &["5", "6"]),
            list("strCache", "", &["Q1", "Q2"])
        );
        assert_eq!(chart(&xml).2, ",Series 1,Series 2\nQ1,5,5\nQ2,6,6\n");
    }

    #[test]
    fn a_scatter_beside_columns_keeps_to_its_own_columns() {
        let xml = format!(
            "<chartSpace><chart><plotArea><barChart><ser><val>{0}</val></ser></barChart><scatterChart><ser><tx><v>Goal</v></tx><xVal>{1}</xVal><yVal>{1}</yVal></ser></scatterChart></plotArea></chart></chartSpace>",
            list("numCache", "General", &["5", "6"]),
            "<numCache><pt idx=\"1048000\"><v>7</v></pt></numCache>"
        );
        assert_eq!(chart(&xml).2, ",Series 1,Series,X,Y\n1,5,Goal,7,7\n2,6,,,\n");
    }

    #[test]
    fn scatters_and_newer_charts_have_rows_too() {
        let xml = format!(
            "<chartSpace><chart><title><tx><strRef><strCache><pt idx=\"0\"><v>By site</v></pt></strCache></strRef></tx><txPr><p/></txPr></title><plotArea><scatterChart><ser><tx><v>Sites</v></tx><xVal>{}</xVal><yVal>{}</yVal></ser></scatterChart></plotArea></chart></chartSpace>",
            list("numCache", "General", &["1", "2"]),
            list("numCache", "General", &["3", "4"])
        );
        assert_eq!(chart(&xml).1, "By site");
        assert_eq!(chart(&xml).2, "Series,X,Y\nSites,1,3\nSites,2,4\n");
        let xml = "<chartSpace><chartData><data id=\"0\"><strDim type=\"cat\"><lvl><pt idx=\"0\">Start</pt><pt idx=\"1\">1</pt></lvl><lvl><pt idx=\"0\">North</pt></lvl></strDim><strDim type=\"colorStr\"><lvl><pt idx=\"0\">Red</pt></lvl></strDim>\
<numDim type=\"val\"><lvl formatCode=\"General\"><pt idx=\"0\">10</pt><pt idx=\"1\">-4</pt></lvl></numDim></data></chartData>\
<chart><plotArea><plotAreaRegion><series layoutId=\"waterfall\"><tx><txData><v>Cost</v></txData></tx><dataId val=\"0\"/></series></plotAreaRegion></plotArea></chart></chartSpace>";
        assert_eq!(
            chart(xml),
            ("waterfall".into(), "".into(), ",Cost\nNorth Start,10\nNorth 1,-4\n".into())
        );
    }
}
