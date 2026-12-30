//! Text measured on real font files. In a test program of its own, because fonts are kept for the
//! whole process and the unit tests measure without any.

use deck_model::fit::{self, Type};
use deck_model::{fonts, markup};

fn add(file: &str) -> bool {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/neutral/fonts/");
    fonts::add(&std::fs::read(format!("{folder}{file}")).unwrap())
}

#[test]
fn text_is_measured_on_the_fonts_that_were_added() {
    // Before any is added, only Arial has widths of its own.
    assert_eq!(fonts::width("Claims", "Inter", false), None);
    assert!(!fonts::has("Inter") && fonts::has("Arial"));
    // Arial's published widths: C 1479, l 455, a 1139, i 455, m 1706, s 1024, of 2048 to the em.
    let arial = fonts::width("Claims", "Arial", false).unwrap();
    assert!((arial - 6258.0 / 2048.0).abs() < 1e-9, "{arial}");
    assert!(fonts::width("Claims", "arial", true).unwrap() > arial);

    assert!(!fonts::add(b"not a font"));
    assert!(add("Inter-Regular.ttf") && add("Inter-Bold.ttf") && add("Inter-Bold.ttf"));
    let (regular, bold) = (
        fonts::width("Claims", "Inter", false).unwrap(),
        fonts::width("Claims", "Inter", true).unwrap(),
    );
    assert!(regular > 2.5 && regular < 3.5, "{regular}");
    assert!(bold > regular);
    // Pairs are kerned, so the two together are narrower than apart.
    let w = |t: &str| fonts::width(t, "Inter", false).unwrap();
    assert!(w("AV") < w("A") + w("V"));
    // A family no pack ships is drawn in Inter, and measured in it.
    assert!(!fonts::has("Larkspur Sans"));
    assert_eq!(fonts::width("Claims", "Larkspur Sans", false), Some(regular));
    // Characters Inter lacks are drawn in some other font, at a full em for Japanese.
    assert!((w("保険金請求") - 5.0).abs() < 1e-9 && w("a保") > w("a") + 0.9);
    // A family is known by the name its styles share, as the renderers know it.
    assert!(add("Inter-SemiBold.ttf") && !fonts::has("Inter SemiBold"));
    // Regular is medium before light, and bold is heavier before lighter.
    let best = |list: &[u16], bold| {
        list.iter().copied().min_by_key(|w| fonts::weight_order(*w, bold)).unwrap()
    };
    assert_eq!((best(&[300, 500, 600], false), best(&[200, 300, 600], false)), (500, 300));
    assert_eq!((best(&[600, 800, 900], true), best(&[400, 600], true)), (800, 600));
    let line = fonts::line("Inter").unwrap();
    assert!((line - 1.21).abs() < 0.01, "{line}");

    // Lines break on those widths, and every line fits its frame.
    let text = "Automating intake frees nineteen hundred hours a quarter by the fourth quarter";
    let set = Type { font: "Inter", size: 24.0, bold: true };
    let wrapped = fit::wrap(&markup::parse(text), 4.0, set);
    for l in &wrapped.lines {
        let on_the_font = fonts::width(&l.text(), "Inter", true).unwrap() * 24.0 / 72.0;
        assert!(on_the_font <= 4.0 && (l.width - on_the_font).abs() < 0.02, "{l:?}");
    }
}
