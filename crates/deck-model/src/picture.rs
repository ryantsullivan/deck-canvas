//! What a picture file is, read from its first bytes: its kind and its size in pixels. The bytes
//! themselves stay with the caller; the layout only needs the size.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Svg,
}

impl Kind {
    pub fn mime(self) -> &'static str {
        match self {
            Kind::Png => "image/png",
            Kind::Jpeg => "image/jpeg",
            Kind::Gif => "image/gif",
            Kind::Webp => "image/webp",
            Kind::Svg => "image/svg+xml",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Kind::Png => "png",
            Kind::Jpeg => "jpeg",
            Kind::Gif => "gif",
            Kind::Webp => "webp",
            Kind::Svg => "svg",
        }
    }
}

/// A picture's kind and size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Info {
    pub kind: Kind,
    pub width: f64,
    pub height: f64,
}

/// Why a picture's size could not be read.
#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// It is a picture, but its size comes later in the file than the bytes given.
    Cut,
    /// A photo stored on its side with a tag that says how to turn it, which PowerPoint and PDF
    /// readers do not follow.
    Turned,
    /// It is not one of the kinds a slide can show, or it is damaged.
    Unknown,
}

/// Read a picture's kind and size from the start of its file.
pub fn read(bytes: &[u8]) -> Result<Info, Problem> {
    let be = |at: usize| bytes.get(at..at + 2).map(|b| f64::from(u16::from_be_bytes([b[0], b[1]])));
    let le = |at: usize| bytes.get(at..at + 2).map(|b| f64::from(u16::from_le_bytes([b[0], b[1]])));
    let (kind, size) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let long = |at| Some(be(at)? * 65_536.0 + be(at + 2)?);
        (Kind::Png, long(16).zip(long(20)))
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        (Kind::Jpeg, jpeg(bytes)?)
    } else if bytes.starts_with(b"GIF8") {
        (Kind::Gif, le(6).zip(le(8)))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        (Kind::Webp, webp(bytes))
    } else {
        (Kind::Svg, Some(svg(bytes)?))
    };
    let (width, height) = size.ok_or(Problem::Cut)?;
    let ok = |v: f64| v.is_finite() && v > 0.0;
    if ok(width) && ok(height) { Ok(Info { kind, width, height }) } else { Err(Problem::Unknown) }
}

/// The size in a JPEG's frame header.
fn jpeg(b: &[u8]) -> Result<Option<(f64, f64)>, Problem> {
    let mut at = 2;
    loop {
        let Some(&[mark, code]) = b.get(at..at + 2).and_then(|s| <&[u8; 2]>::try_from(s).ok())
        else {
            return Ok(None);
        };
        if mark != 0xff {
            return Err(Problem::Unknown);
        }
        if code == 0xff {
            at += 1;
            continue;
        }
        let Some(len) = b.get(at + 2..at + 4) else { return Ok(None) };
        let len = usize::from(u16::from_be_bytes([len[0], len[1]]));
        match code {
            // Every frame header but the tables that share its range.
            0xc0..=0xcf if !matches!(code, 0xc4 | 0xc8 | 0xcc) => {
                let Some(s) = b.get(at + 5..at + 9) else { return Ok(None) };
                let h = f64::from(u16::from_be_bytes([s[0], s[1]]));
                let w = f64::from(u16::from_be_bytes([s[2], s[3]]));
                return Ok(Some((w, h)));
            }
            0xd9 | 0xda => return Err(Problem::Unknown),
            0xe1 => {
                let Some(app) = b.get(at + 4..at + 2 + len) else { return Ok(None) };
                if orientation(app).is_some_and(|o| (2..=8).contains(&o)) {
                    return Err(Problem::Turned);
                }
            }
            _ => {}
        }
        at += 2 + len;
    }
}

/// The orientation tag of an EXIF block: 1 is upright, 2 to 8 turned or mirrored.
fn orientation(app: &[u8]) -> Option<u16> {
    let tiff = app.strip_prefix(b"Exif\0\0")?;
    let little = tiff.starts_with(b"II");
    let short = |at: usize| {
        let b = tiff.get(at..at + 2)?;
        let b = [b[0], b[1]];
        Some(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let long = |at: usize| {
        let (a, b) = (usize::from(short(at)?), usize::from(short(at + 2)?));
        Some(if little { a + (b << 16) } else { (a << 16) + b })
    };
    let start = long(4)?;
    (0..usize::from(short(start)?))
        .map(|i| start + 2 + 12 * i)
        .find(|at| short(*at) == Some(0x0112))
        .and_then(|at| short(at + 8))
}

fn webp(b: &[u8]) -> Option<(f64, f64)> {
    let n = |at: usize, bytes: usize| -> Option<u32> {
        b.get(at..at + bytes).map(|s| s.iter().rev().fold(0, |n, x| (n << 8) | u32::from(*x)))
    };
    let (w, h) = match b.get(12..16)? {
        b"VP8X" => (n(24, 3)? + 1, n(27, 3)? + 1),
        b"VP8L" => {
            let bits = n(21, 4)?;
            ((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
        }
        _ => (n(26, 2)? & 0x3fff, n(28, 2)? & 0x3fff),
    };
    Some((f64::from(w), f64::from(h)))
}

/// The size an SVG gives itself: its `width` and `height`, or its `viewBox`.
fn svg(b: &[u8]) -> Result<(f64, f64), Problem> {
    let text = String::from_utf8_lossy(b);
    // Only a prolog may come before it, so an HTML page that holds a drawing is not one.
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    while !rest.starts_with("<svg") {
        // A doctype may hold declarations of its own between brackets.
        let bracket = rest.find('[').is_some_and(|at| at < rest.find('>').unwrap_or(at));
        let doctype = if bracket { "]" } else { ">" };
        let end = [("<?", "?>"), ("<!--", "-->"), ("<!DOCTYPE svg", doctype), (">", ">")]
            .iter()
            .find(|(open, _)| rest.starts_with(open))
            .and_then(|(_, close)| Some(rest.find(close)? + close.len()))
            .ok_or(Problem::Unknown)?;
        rest = rest[end..].trim_start();
    }
    let tag = &rest[4..];
    let tag = &tag[..tag.find('>').ok_or(Problem::Cut)?];
    let attribute = |name: &str| {
        tag.match_indices(name).find_map(|(at, _)| {
            if !tag[..at].ends_with(char::is_whitespace) {
                return None;
            }
            let rest = tag[at + name.len()..].trim_start().strip_prefix('=')?.trim_start();
            let quote = rest.chars().next().filter(|q| matches!(q, '"' | '\''))?;
            rest[1..].split(quote).next()
        })
    };
    let length = |name: &str| {
        let value = attribute(name)?.trim();
        let digits = value.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let unit = match &value[digits.len()..] {
            "" | "px" => 1.0,
            "pt" => 96.0 / 72.0,
            "in" => 96.0,
            "mm" => 96.0 / 25.4,
            "cm" => 96.0 / 2.54,
            _ => return None,
        };
        digits.trim().parse::<f64>().ok().map(|n| n * unit)
    };
    length("width")
        .zip(length("height"))
        .or_else(|| {
            let view: Vec<f64> = attribute("viewBox")?
                .split([' ', ',', '\n', '\t'])
                .filter_map(|n| n.parse().ok())
                .collect();
            Some((*view.get(2)?, *view.get(3)?))
        })
        .ok_or(Problem::Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(kind: Kind, width: f64, height: f64) -> Result<Info, Problem> {
        Ok(Info { kind, width, height })
    }

    #[test]
    fn sizes_are_read_from_the_first_bytes() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\x01\0\0\0\0\x02\x58rest";
        assert_eq!(read(png), info(Kind::Png, 65_536.0, 600.0));
        assert_eq!(read(&png[..18]), Err(Problem::Cut));
        assert_eq!(read(b"GIF89a\x40\x01\xf0\x00"), info(Kind::Gif, 320.0, 240.0));
        let webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0\x1f\x03\0\x57\x02\0";
        assert_eq!(read(webp), info(Kind::Webp, 800.0, 600.0));
        assert_eq!(read(b"%PDF-1.7"), Err(Problem::Unknown));
        assert_eq!(read(b""), Err(Problem::Unknown));
    }

    #[test]
    fn a_photo_stored_on_its_side_is_told_apart() {
        let frame = b"\xff\xc0\0\x11\x08\x04\x38\x07\x80\x03";
        let plain = [b"\xff\xd8\xff\xe0\0\x04ab".as_slice(), frame].concat();
        assert_eq!(read(&plain), info(Kind::Jpeg, 1920.0, 1080.0));
        assert_eq!(read(&plain[..10]), Err(Problem::Cut));
        let exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0";
        let app = [b"\xff\xd8\xff\xe1\0\x22".as_slice(), exif, b"\0\0\0\0", frame].concat();
        assert_eq!(read(&app), Err(Problem::Turned));
    }

    #[test]
    fn an_svg_gives_its_size_or_its_view() {
        let of = |s: &str| read(s.as_bytes());
        let sized = "<?xml version='1.0'?>\n<svg stroke-width=\"9\" width='2in' height=\"96px\"/>";
        assert_eq!(of(sized), info(Kind::Svg, 192.0, 96.0));
        assert_eq!(
            of("<svg width=\"100%\" height=\"100%\" viewBox=\"0 0 30,20\"/>"),
            info(Kind::Svg, 30.0, 20.0)
        );
        assert_eq!(of("<html><svg width='1' height='1'/></html>"), Err(Problem::Unknown));
        let page = "<!DOCTYPE html><html><svg width='1' height='1'/></html>";
        assert_eq!(of(page), Err(Problem::Unknown));
        let drawn = "<!-- Made by <hand>, not <svg width='9'> --><!DOCTYPE svg PUBLIC \"a\" \"b\"><svg viewBox='0 0 1 2'/>";
        assert_eq!(of(drawn), info(Kind::Svg, 1.0, 2.0));
        let entities =
            "<!DOCTYPE svg PUBLIC \"a\" \"b\" [\n<!ENTITY ns \"c\">\n]>\n<svg viewBox='0 0 1 2'/>";
        assert_eq!(of(entities), info(Kind::Svg, 1.0, 2.0));
        assert_eq!(of("<svg/>"), Err(Problem::Unknown));
    }
}
