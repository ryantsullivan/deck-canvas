//! What a slide shows that its scene only names: the pictures of its deck folder and the blocks
//! other canvases draw. The caller reads them; this crate only places what it is given, so it
//! stays free of I/O.

use std::collections::HashMap;
use std::sync::OnceLock;

use deck_model::picture::Kind;

use crate::embed::Block;

/// Blocks by the id of the item that embeds them, and pictures by their `src`.
#[derive(Clone, Debug, Default)]
pub struct Media {
    pub blocks: HashMap<String, Block>,
    pub pictures: HashMap<String, Picture>,
}

#[derive(Clone, Debug)]
pub enum Picture {
    /// Where the canvas page loads it from.
    Link(String),
    /// The file itself, for exports. `png` is the same picture as a PNG, for whoever cannot show
    /// the file alone; the file stays beside it so its text can be checked.
    File { kind: Kind, bytes: Vec<u8>, png: Option<Vec<u8>> },
}

impl Picture {
    /// The address an SVG `image` shows it from; an exported file carries the picture inside.
    pub fn href(&self) -> String {
        match self {
            Picture::Link(url) => url.clone(),
            Picture::File { png: Some(png), .. } => {
                format!("data:{};base64,{}", Kind::Png.mime(), base64(png))
            }
            Picture::File { kind, bytes, png: None } => {
                format!("data:{};base64,{}", kind.mime(), base64(bytes))
            }
        }
    }
}

/// Nothing to show: every embed and picture is drawn as its placeholder.
pub fn none() -> &'static Media {
    static EMPTY: OnceLock<Media> = OnceLock::new();
    EMPTY.get_or_init(Media::default)
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard_alphabet() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe]), "//4=");
    }
}
