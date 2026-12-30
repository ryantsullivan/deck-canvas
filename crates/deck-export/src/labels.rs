//! Labels that take their words from the workbook's cells: PowerPoint's "Value From Cells", there
//! since 2013. The words are in the field itself too, which is what other readers show.

use std::fmt::Write;

use crate::chart::solid;
use crate::xlsx::column;
use crate::xml::esc;

const NS_C15: &str = "xmlns:c15=\"http://schemas.microsoft.com/office/drawing/2012/chart\"";
const LABEL_EXT: &str = "{CE6537A1-D6FC-4f65-9D91-7224C49458BB}";
const RANGE_EXT: &str = "{02D57815-91ED-43cb-92C2-25804820EDAC}";

/// None of the parts a label can show of its point.
const NO_PARTS: &str = "<c:showLegendKey val=\"0\"/><c:showVal val=\"0\"/><c:showCatName val=\"0\"/>\
<c:showSerName val=\"0\"/><c:showPercent val=\"0\"/><c:showBubbleSize val=\"0\"/>";

/// One point's label.
pub struct Label<'a> {
    pub index: usize,
    pub color: &'a str,
    /// Moved from its usual place by a share of the chart's width and height.
    pub moved: Option<(f64, f64)>,
    /// The side of its point it goes on, as `<c:dLblPos>` has it.
    pub side: Option<&'static str>,
    /// Left out, as it has no room on the slide.
    pub hidden: bool,
}

/// The labels of a series and what the series keeps after its values. `words` are what the cells
/// of the sheet's column `at` say, one for each row of the data.
pub fn from_cells(at: usize, words: &[&str], labels: &[Label]) -> (String, String) {
    if labels.is_empty() {
        return Default::default();
    }
    let mut out = String::from("<c:dLbls>");
    for l in labels {
        if l.hidden {
            let _ =
                write!(out, "<c:dLbl><c:idx val=\"{}\"/><c:delete val=\"1\"/></c:dLbl>", l.index);
            continue;
        }
        let place = l.moved.map_or("<c:layout/>".to_string(), |(x, y)| {
            format!(
                "<c:layout><c:manualLayout><c:x val=\"{x:.5}\"/><c:y val=\"{y:.5}\"/></c:manualLayout></c:layout>"
            )
        });
        let side = l.side.map_or(String::new(), |s| format!("<c:dLblPos val=\"{s}\"/>"));
        let _ = write!(
            out,
            "<c:dLbl><c:idx val=\"{index}\"/>{place}<c:tx><c:rich><a:bodyPr wrap=\"none\"/><a:lstStyle/><a:p>\
<a:fld id=\"{{5D0C1A7E-0000-4000-8000-{index:012X}}}\" type=\"CELLRANGE\"><a:rPr lang=\"en-US\">{}</a:rPr><a:pPr/>\
<a:t>{}</a:t></a:fld><a:endParaRPr lang=\"en-US\"/></a:p></c:rich></c:tx>\
<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr>{side}{NO_PARTS}\
<c:extLst><c:ext uri=\"{LABEL_EXT}\" {NS_C15}><c15:dlblFieldTable/><c15:showDataLabelsRange val=\"1\"/>\
</c:ext></c:extLst></c:dLbl>",
            solid(l.color),
            esc(words.get(l.index).copied().unwrap_or_default()),
            index = l.index,
        );
    }
    // No line from a label to the bar it is for.
    let _ = write!(
        out,
        "{NO_PARTS}<c:extLst><c:ext uri=\"{LABEL_EXT}\" {NS_C15}><c15:showLeaderLines val=\"0\"/></c:ext></c:extLst></c:dLbls>"
    );
    let col = column(at);
    let mut range = format!(
        "<c:extLst><c:ext uri=\"{RANGE_EXT}\" {NS_C15}><c15:datalabelsRange>\
<c15:f>Sheet1!${col}$2:${col}${}</c15:f><c15:dlblRangeCache><c:ptCount val=\"{}\"/>",
        words.len() + 1,
        words.len()
    );
    for (i, words) in words.iter().enumerate() {
        let _ = write!(range, "<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(words));
    }
    range.push_str("</c15:dlblRangeCache></c15:datalabelsRange></c:ext></c:extLst>");
    (out, range)
}
