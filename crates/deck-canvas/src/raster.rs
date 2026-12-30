//! Picture files made fit to leave the project: metadata taken out, and drawn as a PNG where a
//! reader cannot show the file itself.

use std::io::Cursor;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use canvas_engine::render::Fonts;
use deck_model::picture::{self, Kind, Problem};
use image::codecs::{jpeg::JpegEncoder, png::PngEncoder};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader};
use resvg::tiny_skia;
use resvg::usvg::{self, roxmltree};

/// The most pixels on a side of a PNG drawn from an SVG: sharper than any screen shows a slide.
const MAX_SIDE: f64 = 4096.0;

/// Decode a picture that is not an SVG, to see that it is whole and stored the way up it is shown.
pub(crate) fn loads(bytes: &[u8]) -> Result<(), Problem> {
    let decode = || -> image::ImageResult<Orientation> {
        let mut decoder =
            ImageReader::new(Cursor::new(bytes)).with_guessed_format()?.into_decoder()?;
        let orientation = decoder.orientation()?;
        DynamicImage::from_decoder(decoder)?;
        Ok(orientation)
    };
    match decode() {
        Ok(Orientation::NoTransforms) => Ok(()),
        Ok(_) => Err(Problem::Turned),
        Err(_) => Err(Problem::Cut),
    }
}

/// A photo stored on its side, turned the way up it is shown and saved again that way.
pub(crate) fn upright(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = decoder(bytes)?;
    let turn = decoder.orientation().ok()?;
    let profile = decoder.icc_profile().ok()?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(turn);
    let format = if picture.color().has_alpha() { ImageFormat::Png } else { ImageFormat::Jpeg };
    save(picture, format, profile)
}

fn decoder(bytes: &[u8]) -> Option<impl ImageDecoder> {
    ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.into_decoder().ok()
}

pub(crate) fn to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    encode(bytes, ImageFormat::Png)
}

/// A picture small enough to look at, as a PNG: at most `side` pixels each way, and upright.
/// `None` for an SVG, and for what cannot be read.
pub(crate) fn small_png(bytes: &[u8], side: u32) -> Option<Vec<u8>> {
    let mut decoder = decoder(bytes)?;
    let turn = decoder.orientation().ok()?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    if picture.width() > side || picture.height() > side {
        picture = picture.thumbnail(side, side);
    }
    picture.apply_orientation(turn);
    save(picture, ImageFormat::Png, None)
}

fn encode(bytes: &[u8], format: ImageFormat) -> Option<Vec<u8>> {
    let mut decoder = decoder(bytes)?;
    let profile = decoder.icc_profile().ok()?;
    save(DynamicImage::from_decoder(decoder).ok()?, format, profile)
}

/// Save a picture with its colour profile, unless that is for colours it no longer has, such as
/// print colours or, in a JPEG, greys.
fn save(picture: DynamicImage, format: ImageFormat, profile: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let jpeg = format == ImageFormat::Jpeg;
    let picture = if jpeg { picture.to_rgb8().into() } else { picture };
    let space: &[u8] = if picture.color().has_color() { b"RGB " } else { b"GRAY" };
    let profile = profile.filter(|p| p.get(16..20) == Some(space));
    let mut out = Vec::new();
    fn write(
        mut encoder: impl ImageEncoder,
        picture: &DynamicImage,
        profile: Option<Vec<u8>>,
    ) -> Option<()> {
        if let Some(profile) = profile {
            encoder.set_icc_profile(profile).ok()?;
        }
        picture.write_with_encoder(encoder).ok()
    }
    if jpeg {
        write(JpegEncoder::new_with_quality(&mut out, 90), &picture, profile)?;
    } else {
        write(PngEncoder::new(&mut out), &picture, profile)?;
    }
    Some(out)
}

/// A PNG with only the chunks that say how it looks: no text, times or EXIF. One that decodes
/// but has its chunks out of shape is saved again.
pub(crate) fn plain_png(bytes: &[u8]) -> Option<Vec<u8>> {
    chunks(bytes).or_else(|| to_png(bytes))
}

fn chunks(bytes: &[u8]) -> Option<Vec<u8>> {
    const KEPT: [&[u8; 4]; 9] =
        [b"cHRM", b"gAMA", b"iCCP", b"sBIT", b"sRGB", b"cICP", b"bKGD", b"tRNS", b"pHYs"];
    let mut out = bytes.get(..8)?.to_vec();
    let mut at = 8;
    while let Some(head) = bytes.get(at..at + 8) {
        let len = u32::from_be_bytes(head[..4].try_into().ok()?) as usize;
        let chunk = bytes.get(at..at.checked_add(len)?.checked_add(12)?)?;
        // A name that starts with a capital is one the picture cannot be drawn without.
        if head[4].is_ascii_uppercase() || KEPT.iter().any(|k| head[4..] == k[..]) {
            out.extend_from_slice(chunk);
        }
        at += chunk.len();
        if &head[4..] == b"IEND" {
            return Some(out);
        }
    }
    None
}

/// A JPEG without its EXIF, XMP, comments and other notes, or anything after its end, where phones
/// put a second picture. One in print colours, which PDF and
/// PowerPoint readers may show wrong, is saved again in screen colours, and so is one that decodes
/// but has bytes where they do not belong.
pub(crate) fn plain_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    segments(bytes).or_else(|| encode(bytes, ImageFormat::Jpeg))
}

/// The parts of a JPEG that say how it looks, or nothing when they cannot be told apart or need
/// saving again.
fn segments(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = bytes.get(..2)?.to_vec();
    let mut at = 2;
    loop {
        let [mark, code] = *<&[u8; 2]>::try_from(bytes.get(at..at + 2)?).ok()?;
        if mark != 0xff {
            return None;
        }
        if code == 0xff {
            at += 1;
            continue;
        }
        if code == 0xd9 {
            out.extend_from_slice(&[mark, code]);
            return Some(out);
        }
        let len = usize::from(u16::from_be_bytes(bytes.get(at + 2..at + 4)?.try_into().ok()?));
        // The length counts its own two bytes; less means this is no marker.
        let segment = bytes.get(at..at + 2 + len).filter(|_| len >= 2)?;
        match code {
            // A scan: the picture itself, up to the next marker that is not part of it.
            0xda => {
                let data = &bytes[at + segment.len()..];
                let inside = |b: &[u8]| b[0] == 0xff && !matches!(b[1], 0 | 0xd0..=0xd7 | 0xff);
                out.extend_from_slice(segment);
                let Some(end) = data.windows(2).position(inside) else {
                    // Some files leave the end marker out.
                    out.extend_from_slice(data);
                    out.extend_from_slice(b"\xff\xd9");
                    return Some(out);
                };
                out.extend_from_slice(&data[..end]);
                at += end;
            }
            0xc0..=0xcf if !matches!(code, 0xc4 | 0xc8 | 0xcc) && segment.get(9) == Some(&4) => {
                return None;
            }
            // Kept notes: JFIF, the colour profile, and Adobe's colour transform.
            0xe0 | 0xee => out.extend_from_slice(segment),
            0xe2 if segment[4..].starts_with(b"ICC_PROFILE") => out.extend_from_slice(segment),
            0xe1..=0xef | 0xfe => {}
            _ => out.extend_from_slice(segment),
        }
        at += segment.len();
    }
}

/// A WebP without its EXIF and XMP. One with its parts out of shape is saved as a PNG.
pub(crate) fn plain_webp(bytes: &[u8]) -> Option<Vec<u8>> {
    let parts = || {
        let mut out = bytes.get(..12)?.to_vec();
        let end = 8 + u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
        let mut at = 12;
        while at < end {
            let len = u32::from_le_bytes(bytes.get(at + 4..at + 8)?.try_into().ok()?) as usize;
            // Each part has an even length, with a byte to fill it up when need be.
            let part = bytes.get(at..at.checked_add(8 + len + len % 2)?)?;
            at += part.len();
            match &part[..4] {
                b"VP8X" => {
                    let from = out.len();
                    out.extend_from_slice(part);
                    // It no longer says that there is EXIF or XMP to read.
                    *out.get_mut(from + 8)? &= !0x0c;
                }
                b"VP8 " | b"VP8L" | b"ALPH" | b"ANIM" | b"ANMF" | b"ICCP" => {
                    out.extend_from_slice(part);
                }
                _ => {}
            }
        }
        let size = u32::try_from(out.len() - 8).ok()?;
        out[4..8].copy_from_slice(&size.to_le_bytes());
        Some(out)
    };
    parts().or_else(|| to_png(bytes))
}

/// A GIF without its comments and the notes of other tools, still moving if it moved. One with
/// its parts out of shape is saved as a PNG.
pub(crate) fn plain_gif(bytes: &[u8]) -> Option<Vec<u8>> {
    /// The end of a run of blocks, each with its length before it, that starts at `at`.
    fn blocks(bytes: &[u8], mut at: usize) -> Option<usize> {
        loop {
            let len = usize::from(*bytes.get(at)?);
            at += 1 + len;
            if len == 0 {
                return Some(at);
            }
        }
    }
    let table = |packed: u8| if packed & 0x80 == 0 { 0 } else { 6 << (packed & 7) };
    let parts = || {
        let mut at = 13 + table(*bytes.get(10)?);
        let mut out = bytes.get(..at)?.to_vec();
        loop {
            let (end, kept) = match *bytes.get(at)? {
                0x2c => {
                    let data = at + 10 + table(*bytes.get(at + 9)?);
                    (blocks(bytes, data + 1)?, true)
                }
                0x21 => {
                    let label = *bytes.get(at + 1)?;
                    // How long a frame shows, words drawn on it, and how often it all repeats.
                    let repeats = bytes.get(at + 3..at + 14) == Some(b"NETSCAPE2.0");
                    let kept = matches!(label, 0xf9 | 0x01) || (label == 0xff && repeats);
                    (blocks(bytes, at + 2)?, kept)
                }
                0x3b => {
                    out.push(0x3b);
                    return Some(out);
                }
                _ => return None,
            };
            if kept {
                out.extend_from_slice(bytes.get(at..end)?);
            }
            at = end;
        }
    };
    parts().or_else(|| to_png(bytes))
}

/// An SVG with the photos it carries made as plain as one in a file of its own, and any SVG inside
/// it written out as text, so a search for secrets sees it. Nothing comes back when a photo cannot
/// be read, or is somewhere other than an `image`: what cannot be cleaned does not leave.
pub(crate) fn plain_svg(bytes: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let tree = roxmltree::Document::parse_with_options(text, options).ok()?;
    let is_photo = |value: &str| value.to_ascii_lowercase().contains("data:image");
    let mut photos = Vec::new();
    for node in tree.descendants() {
        if node.text().is_some_and(is_photo) {
            return None;
        }
        for attribute in node.attributes() {
            let address = attribute.value().trim_start();
            if !(attribute.name() == "href" && address.to_ascii_lowercase().starts_with("data:")) {
                if is_photo(address) {
                    return None;
                }
                continue;
            }
            let plain = plain_data(&photo_at(address)?)?;
            photos.push((attribute.range_value(), plain));
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, plain) in photos {
        // An entity used twice stands in the file once, so its photo cannot be swapped in place.
        out.push_str(text.get(at..range.start)?);
        out.push_str(&plain);
        at = range.end;
    }
    out.push_str(&text[at..]);
    Some(out.into_bytes())
}

/// The file a data address holds.
fn photo_at(address: &str) -> Option<Vec<u8>> {
    let (head, body) = address.split_once(',')?;
    let mut bytes = Vec::with_capacity(body.len());
    let mut rest = body.as_bytes();
    while let Some((&b, after)) = rest.split_first() {
        let coded = (b == b'%')
            .then(|| std::str::from_utf8(after.get(..2)?).ok())
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        bytes.push(coded.unwrap_or(b));
        rest = if coded.is_some() { &after[2..] } else { after };
    }
    if head.trim_end().to_ascii_lowercase().ends_with("base64") {
        bytes.retain(|b| !b.is_ascii_whitespace() && *b != b'=');
        return STANDARD_NO_PAD.decode(bytes).ok();
    }
    Some(bytes)
}

/// A photo inside an SVG, as a data address without its metadata.
fn plain_data(bytes: &[u8]) -> Option<String> {
    let (kind, plain) = match picture::read(bytes).ok()?.kind {
        Kind::Png => (Kind::Png, plain_png(bytes)?),
        Kind::Jpeg => (Kind::Jpeg, plain_jpeg(bytes)?),
        Kind::Gif | Kind::Webp => (Kind::Png, to_png(bytes)?),
        Kind::Svg => {
            let mut text = String::from("data:image/svg+xml,");
            for b in plain_svg(bytes)? {
                match b {
                    b'%' | b'#' | b'"' | b'\'' | b'<' | b'>' | b'&' | 0..=0x1f | 0x7f.. => {
                        text.push_str(&format!("%{b:02X}"));
                    }
                    _ => text.push(char::from(b)),
                }
            }
            return Some(text);
        }
    };
    Some(format!("data:{};base64,{}", kind.mime(), STANDARD.encode(plain)))
}

/// Read an SVG on its own. Pictures inside it count only when it carries them: it never reads a
/// file or an address.
pub(crate) fn svg_tree(bytes: &[u8], fonts: Option<&Fonts>) -> Option<usvg::Tree> {
    // Browsers and PowerPoint show nothing without the namespace; `usvg` is more forgiving.
    let namespace = b"http://www.w3.org/2000/svg";
    if !bytes.windows(namespace.len()).any(|w| w == namespace) {
        return None;
    }
    let mut options = usvg::Options::default();
    if let Some(fonts) = fonts {
        options.fontdb = Arc::clone(fonts.database());
    }
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    usvg::Tree::from_data(bytes, &options).ok()
}

/// Draw an SVG as a PNG, `scale` pixels to each of its own.
pub(crate) fn svg_png(bytes: &[u8], scale: f64, fonts: &Fonts) -> Option<Vec<u8>> {
    let tree = svg_tree(bytes, Some(fonts))?;
    let (w, h) = (f64::from(tree.size().width()), f64::from(tree.size().height()));
    let scale = scale.min(MAX_SIDE / w.max(h));
    let side = |v: f64| (v * scale).round().max(1.0);
    let (pw, ph) = (side(w), side(h));
    let mut pixmap = tiny_skia::Pixmap::new(pw as u32, ph as u32)?;
    // Fitted to whole pixels on each side, so the picture fills its PNG exactly.
    let fit = tiny_skia::Transform::from_scale((pw / w) as f32, (ph / h) as f32);
    resvg::render(&tree, fit, &mut pixmap.as_mut());
    pixmap.encode_png().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 4, image::Rgb([200, 30, 30]))
            .write_to(&mut out, format)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn metadata_is_taken_out_and_the_picture_stays() {
        let mut jpeg = sample(ImageFormat::Jpeg);
        let note = b"\xff\xe1\0\x16Exif\0\0/home/pat/a.py\xff\xfe\0\x05Pat";
        jpeg.splice(2..2, note.iter().copied());
        jpeg.extend_from_slice(b"\xff\xd8\xff\xe1/home/pat/second");
        let plain = plain_jpeg(&jpeg).unwrap();
        assert!(!String::from_utf8_lossy(&plain).contains("Pat"));
        assert!(!String::from_utf8_lossy(&plain).contains("pat"));
        assert_eq!(image::load_from_memory(&plain).unwrap().width(), 8);

        // Stray bytes between two parts: decoders step over them, so it is saved again.
        let after_exif = 2 + 24;
        jpeg.splice(after_exif..after_exif, *b"Pat");
        let plain = plain_jpeg(&jpeg).unwrap();
        assert!(!String::from_utf8_lossy(&plain).contains("Pat"));
        assert_eq!(image::load_from_memory(&plain).unwrap().width(), 8);

        jpeg.splice(2..2, *b"\xff\xe2\0\0");
        assert_eq!(segments(&jpeg), None);

        let mut png = sample(ImageFormat::Png);
        let end = png.len() - 12;
        png.splice(end..end, b"\0\0\0\x05tEXta\0Pat\0\0\0\0".iter().copied());
        let plain = plain_png(&png).unwrap();
        assert!(!String::from_utf8_lossy(&plain).contains("Pat"));
        assert_eq!(image::load_from_memory(&plain).unwrap().height(), 4);
        assert_eq!(chunks(&png[..end]), None);
    }

    #[test]
    fn a_webp_and_a_gif_lose_their_notes_too() {
        let webp = sample(ImageFormat::WebP);
        let part = |name: &[u8; 4], body: &[u8]| {
            let len = (body.len() as u32).to_le_bytes();
            let fill = &[0][..body.len() % 2];
            [name.as_slice(), &len, body, fill].concat()
        };
        let head = part(b"VP8X", &[0x0c, 0, 0, 0, 7, 0, 0, 3, 0, 0]);
        let body = [head, webp[12..].to_vec(), part(b"EXIF", b"Pat's"), part(b"XMP ", b"Pat")];
        let body = body.concat();
        let size = (body.len() as u32 + 4).to_le_bytes();
        let noted = [b"RIFF".as_slice(), &size, b"WEBP", &body].concat();
        let plain = plain_webp(&noted).unwrap();
        assert!(!String::from_utf8_lossy(&plain).contains("Pat"));
        assert!(plain.starts_with(b"RIFF"));
        assert_eq!(plain[20], 0);
        assert_eq!(image::load_from_memory(&plain).unwrap().width(), 8);
        assert_eq!(plain_webp(&webp).unwrap(), webp);

        let gif = sample(ImageFormat::Gif);
        let mut noted = gif.clone();
        let end = noted.len() - 1;
        noted.splice(end..end, *b"\x21\xfe\x03Pat\0\x21\xff\x0bXMP DataXMP\x03Pat\0");
        assert_eq!(plain_gif(&noted).unwrap(), gif);
        noted.insert(end, 7);
        assert!(plain_gif(&noted).unwrap().starts_with(b"\x89PNG"));
    }

    #[test]
    fn a_photo_saved_again_keeps_the_colors_it_had() {
        let picture = || image::RgbImage::from_pixel(8, 4, image::Rgb([200, 30, 30])).into();
        let profile = |space: &[u8]| Some([&[0; 16], space, &[0; 108]].concat());
        let kept = |bytes: &[u8]| decoder(bytes).unwrap().icc_profile().unwrap();
        let wide = save(picture(), ImageFormat::Jpeg, profile(b"RGB ")).unwrap();
        assert_eq!(kept(&wide), profile(b"RGB "));
        assert_eq!(kept(&upright(&wide).unwrap()), profile(b"RGB "));
        assert_eq!(kept(&to_png(&wide).unwrap()), profile(b"RGB "));
        let print = save(picture(), ImageFormat::Jpeg, profile(b"CMYK")).unwrap();
        assert_eq!(kept(&print), None);
    }

    #[test]
    fn photos_inside_an_svg_lose_their_metadata_too() {
        let mut jpeg = sample(ImageFormat::Jpeg);
        jpeg.splice(2..2, *b"\xff\xe1\0\x16Exif\0\0/home/pat/a.py");
        let kept = STANDARD.encode(plain_jpeg(&jpeg).unwrap());
        let photo = STANDARD.encode(&jpeg);
        let svg = |data: &str| {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 4"><title>All data: 9</title><image width="8" height="4" href="{data}"/></svg>"#
            )
        };
        let plain =
            |data: &str| plain_svg(svg(data).as_bytes()).map(|b| String::from_utf8(b).unwrap());
        let clean = Some(svg(&format!("data:image/jpeg;base64,{kept}")));

        // However the tool that saved it breaks the lines or writes the letters.
        let (a, b) = photo.split_at(76);
        assert_eq!(plain(&format!("data:image/jpeg;base64,{a}&#x0A;\n  {b}")), clean);
        let coded = photo.replace('+', "%2B").replace('/', "%2f").replace('=', "%3D");
        assert_eq!(plain(&format!("data:image/jpg;base64,{coded}")), clean);

        // An SVG in another can be searched, and still draws.
        let inner = svg("").replace("<image", "<!-- /home/pat/b --><image");
        let coded = inner.replace('/', "%2F").replace('<', "%3C").replace('"', "%22");
        for data in [
            format!("data:image/svg+xml;base64,{}", STANDARD.encode(&inner)),
            format!("data:image/svg+xml,{coded}"),
        ] {
            let nested = plain(&data).unwrap();
            assert!(nested.contains("/home/pat/b"), "{nested}");
            assert!(svg_tree(nested.as_bytes(), None).is_some());
        }

        assert_eq!(plain("data:image/png;base64,iVBOR"), None);
        assert_eq!(plain("photo.png"), Some(svg("photo.png")));
        let styled = svg("").replace(
            "<image",
            &format!("<style>a{{b:url(data:image/jpeg;base64,{photo})}}</style><image"),
        );
        assert_eq!(plain_svg(styled.as_bytes()), None);
    }

    #[test]
    fn an_svg_fills_its_png_and_shows_only_the_photos_it_carries() {
        let svg = |body: &str| {
            format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 0.5">{body}</svg>"##)
        };
        let drawn = |body: &str| {
            let png = svg_png(svg(body).as_bytes(), 40.0, &Fonts::new()).unwrap();
            image::load_from_memory(&png).unwrap().to_rgba8()
        };
        let red = drawn(r##"<rect width="1" height="0.5" fill="#f00"/>"##);
        assert_eq!(red.dimensions(), (40, 20));
        assert_eq!(red.get_pixel(39, 19).0, [255, 0, 0, 255]);

        let photo = deck_export::media::Picture::File {
            kind: deck_model::picture::Kind::Png,
            bytes: sample(ImageFormat::Png),
            png: None,
        };
        let inside = drawn(&format!(r#"<image width="1" height="0.5" href="{}"/>"#, photo.href()));
        assert_eq!(inside.get_pixel(20, 10).0, [200, 30, 30, 255]);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.png");
        std::fs::write(&file, sample(ImageFormat::Png)).unwrap();
        let outside =
            drawn(&format!(r#"<image width="1" height="0.5" href="{}"/>"#, file.display()));
        assert_eq!(outside.get_pixel(20, 10).0[3], 0);
        assert!(svg_tree(b"<svg width='1' height='1'/>", None).is_none(), "no namespace");
    }
}
