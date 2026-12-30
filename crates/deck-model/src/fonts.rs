//! The real fonts text is measured with. Whoever reads a pack's fonts, the engine or the canvas
//! page, adds them here once; [`width`] then shapes text on them (rustybuzz, the shaper the PNG and
//! PDF renderers use), so a line breaks where every renderer and PowerPoint break it.
//!
//! Fonts are kept by family for the life of the process: a family means the same files in every
//! pack, as it does to the renderers. Text in a family that was not added is measured in Inter, as
//! it is drawn, and Arial, which every PowerPoint has and no pack ships, by its published widths.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, RwLock};

use rustybuzz::ttf_parser::{self, PlatformId, name::Name, name_id};
use rustybuzz::{Face, UnicodeBuffer};

use crate::{arial, fit};

/// The family text falls back to, in the renderers and here.
const FALLBACK: &str = "inter";

/// Weights from here up are bold.
const BOLD: u16 = 600;

/// The most measured words kept. The words of a long deck fit many times over.
const KEPT: usize = 50_000;

struct Added {
    weight: u16,
    italic: bool,
    face: Face<'static>,
    /// The bytes the face reads, to tell whether a file was added before.
    data: &'static [u8],
}

#[derive(Default)]
struct Fonts {
    families: HashMap<String, Vec<Arc<Added>>>,
    /// The widths of words in ems, by family, weight and text.
    words: HashMap<(String, bool), HashMap<String, f64>>,
    /// Every file that was ever added, as packs come and go.
    files: Vec<Arc<Added>>,
    /// How often a face came or went.
    turn: u64,
}

static FONTS: LazyLock<RwLock<Fonts>> = LazyLock::new(Default::default);

/// How wide text is, in ems, on a font.
enum Measure {
    Face(Arc<Added>),
    Arial(bool),
}

/// The names a face's family goes by, in every language: the family all its styles share, or where
/// it has none, the one of older programs. The renderers know a face by the same names.
fn families(face: &ttf_parser::Face<'_>) -> Vec<String> {
    let named = |id| -> Vec<String> {
        let names = face.names().into_iter().filter(|n| n.name_id == id);
        // Names in the old Macintosh encoding are read where they are plain ASCII, as in it.
        let read = |n: Name<'_>| {
            let plain = n.platform_id == PlatformId::Macintosh && n.name.is_ascii();
            n.to_string().or_else(|| plain.then(|| String::from_utf8_lossy(n.name).into_owned()))
        };
        names.filter_map(read).map(|name| name.to_lowercase()).collect()
    };
    let mut out = named(name_id::TYPOGRAPHIC_FAMILY);
    if out.is_empty() {
        out = named(name_id::FAMILY);
    }
    out.sort();
    out.dedup();
    out
}

/// How well a weight stands in for regular, or for bold: the lowest is drawn. This is the order of
/// CSS, which browsers and the renderers follow: medium before light for regular, and heavier
/// before lighter for bold.
pub fn weight_order(weight: u16, bold: bool) -> (u8, u16) {
    match (weight, bold) {
        (400..=500, false) => (0, weight - 400),
        (..400, false) => (1, 400 - weight),
        (_, false) => (2, weight),
        (700.., true) => (0, weight - 700),
        (_, true) => (1, 700 - weight),
    }
}

/// Add a TrueType or OpenType file. Returns whether it holds a font.
pub fn add(data: &[u8]) -> bool {
    let Ok(read) = ttf_parser::Face::parse(data, 0) else { return false };
    let names = families(&read);
    let (weight, italic) = (read.weight().to_number(), read.is_italic());
    let mut fonts = FONTS.write().expect("fonts lock");
    let known = |f: &Arc<Added>| f.data == data;
    if names.is_empty()
        || names.iter().any(|n| fonts.families.get(n).is_some_and(|l| l.iter().any(known)))
    {
        return !names.is_empty();
    }
    let added = match fonts.files.iter().find(|f| known(f)).cloned() {
        Some(back) => back,
        None => {
            // Kept for good: packs are few, and each file is kept once.
            let data: &'static [u8] = Box::leak(data.to_vec().into_boxed_slice());
            let Some(face) = Face::from_slice(data, 0) else { return false };
            let added = Arc::new(Added { weight, italic, face, data });
            fonts.files.push(added.clone());
            added
        }
    };
    for name in names {
        let list = fonts.families.entry(name).or_default();
        list.retain(|f| (f.weight, f.italic) != (weight, italic));
        list.push(added.clone());
    }
    fonts.words.clear();
    fonts.turn += 1;
    true
}

/// Forget one face of a family.
pub fn remove(family: &str, weight: u16, italic: bool) {
    let mut fonts = FONTS.write().expect("fonts lock");
    let is = |f: &&Arc<Added>| (f.weight, f.italic) == (weight, italic);
    let list = fonts.families.get(&family.to_lowercase());
    let Some(gone) = list.and_then(|l| l.iter().find(is)).cloned() else { return };
    // A face goes by a name in each language.
    fonts.families.retain(|_, list| {
        list.retain(|f| !Arc::ptr_eq(f, &gone));
        !list.is_empty()
    });
    fonts.words.clear();
    fonts.turn += 1;
}

/// Whether text in `family` is measured on that family's own widths.
pub fn has(family: &str) -> bool {
    let family = family.to_lowercase();
    family == "arial" || FONTS.read().expect("fonts lock").families.contains_key(&family)
}

impl Fonts {
    fn measure(&self, family: &str, bold: bool) -> Option<Measure> {
        let list = match self.families.get(family) {
            None if family == "arial" => return Some(Measure::Arial(bold)),
            None => self.families.get(FALLBACK)?,
            Some(list) => list,
        };
        list.iter()
            .min_by_key(|f| (f.italic, weight_order(f.weight, bold)))
            .map(|f| Measure::Face(f.clone()))
    }
}

impl Measure {
    fn ems(&self, text: &str, bold: bool) -> f64 {
        match self {
            Measure::Arial(bold) => arial::ems(text, *bold),
            Measure::Face(f) => {
                let mut buffer = UnicodeBuffer::new();
                buffer.push_str(text);
                buffer.guess_segment_properties();
                let shaped = rustybuzz::shape(&f.face, &[], buffer);
                let em = f64::from(f.face.units_per_em());
                let glyphs = shaped.glyph_infos().iter().zip(shaped.glyph_positions());
                let ems: f64 = glyphs
                    .map(|(glyph, at)| match text[glyph.cluster as usize..].chars().next() {
                        // The font lacks this one, so it is drawn in some other font.
                        Some(c) if glyph.glyph_id == 0 => fit::em(c),
                        _ => f64::from(at.x_advance) / em,
                    })
                    .sum();
                // A family without a bold is thickened by the renderers, and a little wider.
                if bold && f.weight < BOLD { ems * 1.05 } else { ems }
            }
        }
    }
}

/// One face of a family, for words set in any weight.
#[derive(Clone)]
pub(crate) struct Cut {
    measure: Option<std::rc::Rc<Measure>>,
    bold: bool,
}

/// How often a face came or went, to know when a [`Cut`] is out of date.
pub(crate) fn turn() -> u64 {
    FONTS.read().expect("fonts lock").turn
}

/// The face that words of a weight are drawn in: the nearest on the same side first, as in CSS.
pub(crate) fn cut(family: &str, weight: u16, italic: bool) -> Cut {
    let family = family.to_lowercase();
    let bold = weight >= BOLD;
    let fonts = FONTS.read().expect("fonts lock");
    let list = match fonts.families.get(&family) {
        None if family == "arial" => {
            return Cut { measure: Some(std::rc::Rc::new(Measure::Arial(bold))), bold };
        }
        None => fonts.families.get(FALLBACK),
        list => list,
    };
    let far = |w: u16| match weight {
        400..=500 if (weight..=500).contains(&w) => (0, w - weight),
        400..=500 if w < weight => (1, weight - w),
        400..=500 => (2, w - weight),
        501.. if w >= weight => (0, w - weight),
        501.. => (1, weight - w),
        _ if w <= weight => (0, weight - w),
        _ => (1, w - weight),
    };
    let best = list.and_then(|l| l.iter().min_by_key(|f| (f.italic != italic, far(f.weight))));
    Cut { measure: best.map(|f| std::rc::Rc::new(Measure::Face(f.clone()))), bold }
}

impl Cut {
    /// The width of text in ems.
    pub fn ems(&self, text: &str) -> f64 {
        match &self.measure {
            Some(m) => m.ems(text, self.bold),
            None => text.chars().map(fit::em).sum::<f64>() * if self.bold { 1.05 } else { 1.0 },
        }
    }

    /// How far its letters go up and down from the line, and the height of a small letter, in ems.
    pub fn rise(&self) -> (f64, f64, f64) {
        match self.measure.as_deref() {
            Some(Measure::Face(f)) => {
                let em = f64::from(f.face.units_per_em());
                let of = |n: i16| f64::from(n) / em;
                let x = f.face.x_height().map_or(0.5, of);
                (of(f.face.ascender()), -of(f.face.descender()), x)
            }
            Some(Measure::Arial(_)) => (0.905, 0.212, 0.519),
            None => (0.95, 0.25, 0.5),
        }
    }
}

/// The width of text in ems, or none when neither its family nor Inter was added.
pub fn width(text: &str, family: &str, bold: bool) -> Option<f64> {
    let key = (family.to_lowercase(), bold);
    let (measure, turn) = {
        let fonts = FONTS.read().expect("fonts lock");
        if let Some(ems) = fonts.words.get(&key).and_then(|words| words.get(text)) {
            return Some(*ems);
        }
        (fonts.measure(&key.0, bold)?, fonts.turn)
    };
    let ems = measure.ems(text, bold);
    let mut fonts = FONTS.write().expect("fonts lock");
    if fonts.turn != turn {
        // Another face may have come in the meantime.
        return Some(ems);
    }
    if fonts.words.values().map(HashMap::len).sum::<usize>() >= KEPT {
        fonts.words.clear();
    }
    fonts.words.entry(key).or_default().insert(text.to_string(), ems);
    Some(ems)
}

/// The line spacing a family asks for, as a multiple of its size, which is what PowerPoint gives a
/// line at 100%. Windows programs take it from the font's Windows metrics, and add only the part of
/// the line gap those do not cover, unless the font asks for its typographic ones.
pub fn line(family: &str) -> Option<f64> {
    let family = family.to_lowercase();
    match FONTS.read().expect("fonts lock").measure(&family, false)? {
        Measure::Arial(_) => Some(arial::LINE),
        Measure::Face(f) => {
            let own = i32::from(f.face.ascender()) - i32::from(f.face.descender())
                + i32::from(f.face.line_gap());
            let units = match f.face.tables().os2 {
                Some(os2) if !os2.use_typographic_metrics() => {
                    // The descender is given as a negative number here.
                    let windows =
                        i32::from(os2.windows_ascender()) - i32::from(os2.windows_descender());
                    if windows > 0 { windows.max(own) } else { own }
                }
                _ => own,
            };
            Some(f64::from(units) / f64::from(f.face.units_per_em()))
        }
    }
}
