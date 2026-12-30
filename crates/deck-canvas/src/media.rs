//! The pictures of a deck folder: read for the layout (their size), the exports (their bytes) and
//! the canvas page (over HTTP).

use std::collections::HashMap;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use canvas_engine::Engine;
use canvas_engine::axum::Json;
use canvas_engine::axum::http::{StatusCode, header};
use canvas_engine::axum::response::{IntoResponse, Response};
use canvas_engine::render::Fonts;
use deck_export::media::{Media, Picture};
use deck_model::layout::{ItemKind, Scene};
use deck_model::model::Rect;
use deck_model::picture::{self, Info, Kind, Problem};
use serde_json::{Value, json};

use crate::module::{deck_path, drawing_module, embed_blocks, inside, read_csv};
use crate::raster;

/// The largest picture shown, in bytes.
const MAX_PICTURE: u64 = 20 * 1024 * 1024;

/// A picture's size, or why it cannot be shown.
type Known = Result<Info, Problem>;

/// What each picture file was found to be, by path, with the version it was read at: reading one
/// whole to see that it is not damaged is worth doing once.
static KNOWN: Mutex<Option<HashMap<PathBuf, (String, Known)>>> = Mutex::new(None);

fn open(folder: &Path, src: &str) -> Result<(PathBuf, String), String> {
    if !canvas_engine::docs::is_project_path(src) {
        return Err(format!(
            "`{src}` must be a path inside the deck folder, such as `assets/photo.png`"
        ));
    }
    let path = folder.join(src);
    inside(folder, &path, src)?;
    let meta = path.metadata().map_err(|e| format!("`{src}` could not be read: {e}"))?;
    if !meta.is_file() {
        return Err(format!("`{src}` is not a file"));
    }
    if meta.len() > MAX_PICTURE {
        return Err(format!("`{src}` is larger than 20 MB; save a smaller copy"));
    }
    let changed = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis());
    Ok((path, format!("{:x}-{changed:x}", meta.len())))
}

fn read(path: &Path, src: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("`{src}` could not be read: {e}"))
}

fn why(src: &str, problem: Problem) -> String {
    match problem {
        Problem::Turned => format!(
            "`{src}` is a photo stored on its side, which exports would show that way; save an upright copy"
        ),
        Problem::Cut => format!("`{src}` is damaged and cannot be drawn"),
        Problem::Unknown => format!("`{src}` is not a PNG, JPEG, GIF, WebP or SVG picture"),
    }
}

/// What a file is, read whole: one that starts like a picture may still be damaged.
fn examine(bytes: &[u8]) -> Result<Info, Problem> {
    let info = picture::read(bytes)?;
    if info.kind != Kind::Svg {
        raster::loads(bytes)?;
        return Ok(info);
    }
    // The size the exports draw it at, which differs when an SVG gives only one of its sides.
    let size = raster::svg_tree(bytes, None).ok_or(Problem::Cut)?.size();
    Ok(Info { width: size.width().into(), height: size.height().into(), ..info })
}

/// The size of a picture that is not in a deck yet.
pub(crate) fn size(src: &str, bytes: &[u8]) -> Result<(f64, f64), String> {
    match examine(bytes) {
        Ok(info) => Ok((info.width, info.height)),
        // Bringing it into a deck turns it upright.
        Err(Problem::Turned) => raster::upright(bytes)
            .and_then(|b| examine(&b).ok())
            .map(|info| (info.width, info.height))
            .ok_or_else(|| why(src, Problem::Cut)),
        Err(problem) => Err(why(src, problem)),
    }
}

/// A picture's kind and size, and a version that changes when the file does. A file that starts
/// like a picture but cannot be drawn is a problem here, before anything is laid out with it.
pub(crate) fn picture_info(folder: &Path, src: &str) -> Result<(Info, String), String> {
    let (path, version) = open(folder, src)?;
    let known = |map: &Option<HashMap<PathBuf, (String, Known)>>| {
        let (at, known) = map.as_ref()?.get(&path)?;
        (*at == version).then(|| known.clone())
    };
    let lock = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let hit = known(&lock());
    let info = match hit {
        Some(info) => info,
        None => {
            // A file that cannot be opened now may be later, so only what is in it is kept.
            let info = examine(&read(&path, src)?);
            let mut map = lock();
            let map = map.get_or_insert_default();
            if map.len() >= 1024 {
                map.clear();
            }
            map.insert(path, (version.clone(), info.clone()));
            info
        }
    };
    info.map(|info| (info, version)).map_err(|p| why(src, p))
}

/// What the page needs to lay out a picture: its size and its version, for its address.
pub(crate) fn describe(folder: &Path, src: &str) -> Value {
    match picture_info(folder, src) {
        Ok((info, version)) => {
            json!({ "picture": { "width": info.width, "height": info.height, "version": version } })
        }
        Err(e) => json!({ "error": e }),
    }
}

/// `GET /api/deck/asset?deck=<path>&src=<file>&v=<version>`: the picture itself. The version is in
/// its address, so a browser may keep it.
pub(crate) async fn asset(root: &Path, q: &HashMap<String, String>) -> Response {
    let folder = match deck_path(&json!({ "path": q.get("deck") })) {
        Ok(deck) => root.join(deck),
        Err(e) => return (StatusCode::BAD_REQUEST, e.0).into_response(),
    };
    let src = q.get("src").cloned().unwrap_or_default();
    let read = tokio::task::spawn_blocking(move || {
        let (path, _) = open(&folder, &src)?;
        let bytes = read(&path, &src)?;
        let info = picture::read(&bytes).map_err(|p| why(&src, p))?;
        Ok::<_, String>((info.kind, bytes))
    })
    .await;
    match read {
        Ok(Ok((kind, bytes))) => (
            [
                (header::CONTENT_TYPE, kind.mime()),
                (header::CACHE_CONTROL, "private, max-age=31536000, immutable"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                // An SVG opened by itself is a page of its own: nothing in it runs or loads.
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'none'; style-src 'unsafe-inline'; img-src data:; sandbox",
                ),
            ],
            bytes,
        )
            .into_response(),
        Ok(Err(why)) => (StatusCode::NOT_FOUND, why).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// `POST /api/deck/asset?deck=<path>&name=<file name>` with a picture's bytes: keep a copy in the
/// deck's `assets` folder, upright and without the notes cameras and tools leave in it, and answer
/// with its `src`, `width` and `height`.
pub(crate) async fn keep(root: &Path, q: &HashMap<String, String>, bytes: Vec<u8>) -> Response {
    let folder = match deck_path(&json!({ "path": q.get("deck") })) {
        Ok(deck) => root.join(deck),
        Err(e) => return (StatusCode::BAD_REQUEST, e.0).into_response(),
    };
    let name = q.get("name").cloned().unwrap_or_default();
    match tokio::task::spawn_blocking(move || save(&folder, &name, bytes)).await {
        Ok(Ok(kept)) => Json(kept).into_response(),
        Ok(Err(why)) => (StatusCode::BAD_REQUEST, why).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// The most bytes a request to keep a picture may hold.
pub(crate) const MAX_UPLOAD: usize = MAX_PICTURE as usize;

pub(crate) fn save(folder: &Path, name: &str, bytes: Vec<u8>) -> Result<Value, String> {
    if !folder.join("deck.json").is_file() {
        return Err("there is no such deck".into());
    }
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let bytes = match examine(&bytes) {
        Err(Problem::Turned) => raster::upright(&bytes).ok_or_else(|| why(name, Problem::Cut))?,
        Err(problem) => return Err(why(name, problem)),
        Ok(_) => bytes,
    };
    let plain = match picture::read(&bytes).map_err(|p| why(name, p))?.kind {
        Kind::Png => raster::plain_png(&bytes),
        Kind::Jpeg => raster::plain_jpeg(&bytes),
        Kind::Svg => raster::plain_svg(&bytes),
        Kind::Gif => raster::plain_gif(&bytes),
        Kind::Webp => raster::plain_webp(&bytes),
    };
    let bytes = plain.ok_or_else(|| {
        format!("`{name}` holds a picture that could not be read; save it as a PNG and try again")
    })?;
    let info = examine(&bytes).map_err(|p| why(name, p))?;
    // Saved again, it may be larger than it came.
    if bytes.len() > MAX_UPLOAD {
        return Err(format!("`{name}` is larger than 20 MB as it would be kept"));
    }
    let path = format!("assets/{}.{}", plain_name(stem, "picture"), info.kind.extension());
    let src = put(folder, &path, &bytes)?;
    Ok(json!({ "src": src, "width": info.width, "height": info.height }))
}

/// Write a file into the deck folder and return its path: `path`, or with a number after its name
/// when a different file is there already.
pub(crate) fn put(folder: &Path, path: &str, bytes: &[u8]) -> Result<String, String> {
    let mut within = folder.to_path_buf();
    for part in Path::new(path).parent().into_iter().flatten() {
        within.push(part);
        // One folder at a time, so nothing is made behind a link that leads outside.
        match std::fs::create_dir(&within) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => {
                return Err(format!("the folder of `{path}` could not be made: {e}"));
            }
            _ => inside(folder, &within, path)?,
        }
    }
    let (stem, extension) = path.rsplit_once('.').unwrap_or((path, ""));
    // Room for the number: a drawing module's name has a most of 64 characters.
    let start = stem.rfind('/').map_or(0, |at| at + 1);
    let short: String = stem[start..].chars().take(56).collect();
    let short = format!("{}{short}", &stem[..start]);
    for n in 1.. {
        let name = if n == 1 { path.to_string() } else { format!("{short}-{n}.{extension}") };
        let to = folder.join(&name);
        let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&to);
        match made.and_then(|mut f| f.write_all(bytes)) {
            Ok(()) => {}
            // The same file again is the one already there.
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                if inside(folder, &to, &name).is_err()
                    || std::fs::read(&to).ok().as_deref() != Some(bytes)
                {
                    continue;
                }
            }
            Err(e) => return Err(format!("`{name}` could not be written: {e}")),
        }
        return Ok(name);
    }
    unreachable!("there is always a next number")
}

/// `POST /api/deck/bring` with `{ "from": <deck>, "to": <deck>, "files": [...] }`: copy the CSVs,
/// drawing modules and pictures that pasted elements read from one deck of the project to another.
/// Answers `{ "files": { <old>: <new> }, "missing": [<why>] }`.
pub(crate) async fn bring(root: &Path, ask: Value) -> Response {
    let folder = |key: &str| deck_path(&json!({ "path": ask.get(key) })).map(|d| root.join(d));
    let (from, to) = match (folder("from"), folder("to")) {
        (Ok(from), Ok(to)) => (from, to),
        (Err(e), _) | (_, Err(e)) => return (StatusCode::BAD_REQUEST, e.0).into_response(),
    };
    let files = ask["files"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let files: Vec<String> = files.map(str::to_string).collect();
    match tokio::task::spawn_blocking(move || copy(&from, &to, &files)).await {
        Ok(Ok(brought)) => Json(brought).into_response(),
        Ok(Err(why)) => (StatusCode::BAD_REQUEST, why).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

fn copy(from: &Path, to: &Path, files: &[String]) -> Result<Value, String> {
    if !to.join("deck.json").is_file() {
        return Err("there is no such deck".into());
    }
    let one = |file: &String| {
        let bytes = read(&open(from, file)?.0, file)?;
        // Only what a slide can read: a drawing module, a picture, or rows, whatever their file
        // is called.
        if file.ends_with(".jsx") {
            drawing_module(from, file)?;
        } else if examine(&bytes).is_err() {
            read_csv(from, file)?;
        }
        put(to, file, &bytes)
    };
    let mut brought = serde_json::Map::new();
    let mut missing = Vec::new();
    for file in files {
        match one(file) {
            Ok(at) => drop(brought.insert(file.clone(), at.into())),
            Err(why) => missing.push(why),
        }
    }
    Ok(json!({ "files": brought, "missing": missing }))
}

/// A file name in small letters, digits and dashes, at most 48 of them; `other` when none are left,
/// and before a name that Windows keeps for itself.
pub(crate) fn plain_name(name: &str, other: &str) -> String {
    let words: Vec<String> = name
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let short: String = words.join("-").chars().take(48).collect();
    let short = short.trim_end_matches('-');
    if short.is_empty() {
        other.into()
    } else if canvas_engine::os::name_problem(short).is_some() {
        format!("{other}-{short}")
    } else {
        short.into()
    }
}

/// Who draws the pictures, which decides the files they can take.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum For {
    /// A browser, showing an exported HTML file.
    Browser,
    /// Our own renderer: `look`, PNG and PDF.
    Render,
    /// Another canvas, which takes PNG, JPEG and GIF from a block.
    Embed,
    /// PowerPoint, which shows an SVG beside a PNG of it.
    PowerPoint,
}

/// The pictures scenes show, ready for `who`: without the metadata cameras and tools leave in them,
/// and as a PNG where `who` cannot draw the file itself. One that cannot be read is left out, and
/// drawn as its placeholder.
pub(crate) async fn pictures(
    fonts: Fonts,
    folder: &Path,
    scenes: &[&Scene],
    who: For,
) -> HashMap<String, Picture> {
    // How many inches of slide a pixel of each picture takes, where it is shown largest.
    let mut wanted: HashMap<String, f64> = HashMap::new();
    for item in scenes.iter().flat_map(|s| s.leaves()) {
        if let ItemKind::Image(p) = &item.kind {
            let whole = item.rect.w / (1.0 - 2.0 * p.crop(&item.rect).0);
            let widest = wanted.entry(p.src.clone()).or_default();
            *widest = widest.max(whole / p.width);
        }
    }
    let folder = folder.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let ready = |(src, inches): (String, f64)| {
            let (path, _) = open(&folder, &src).ok()?;
            let bytes = read(&path, &src).ok()?;
            let info = picture::read(&bytes).ok()?;
            Some((src, prepare(info.kind, bytes, inches, who, &fonts)?))
        };
        wanted.into_iter().filter_map(ready).collect()
    })
    .await
    .unwrap_or_default()
}

fn prepare(
    kind: Kind,
    bytes: Vec<u8>,
    inches_per_px: f64,
    who: For,
    fonts: &Fonts,
) -> Option<Picture> {
    let file = |kind, bytes| Some(Picture::File { kind, bytes, png: None });
    match kind {
        Kind::Png => file(kind, raster::plain_png(&bytes)?),
        Kind::Jpeg => file(kind, raster::plain_jpeg(&bytes)?),
        Kind::Gif => file(kind, bytes),
        Kind::Webp => file(Kind::Png, raster::to_png(&bytes)?),
        Kind::Svg => {
            let bytes = raster::plain_svg(&bytes)?;
            // Our renderer leaves out the photos inside an SVG it draws as a picture.
            let holds_photos = bytes.windows(6).any(|w| w == b"<image");
            // 220 pixels to the inch, as PowerPoint keeps pictures for print.
            let as_png = match who {
                For::Embed | For::PowerPoint => true,
                For::Render => holds_photos,
                For::Browser => false,
            };
            let png = match as_png {
                true => Some(raster::svg_png(&bytes, inches_per_px * 220.0, fonts)?),
                false => None,
            };
            Some(Picture::File { kind, bytes, png })
        }
    }
}

/// Everything a scene shows in `area`: its pictures and the blocks other canvases draw.
pub(crate) async fn media(
    engine: &Arc<Engine>,
    fonts: Fonts,
    folder: &Path,
    scene: &Scene,
    area: &Rect,
    who: For,
) -> Media {
    let scenes = [scene];
    let (blocks, pictures) =
        tokio::join!(embed_blocks(engine, scene, area), pictures(fonts, folder, &scenes, who));
    Media { blocks, pictures }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_kept_is_plain_upright_and_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(save(root, "x.png", vec![]).unwrap_err().contains("no such deck"));
        std::fs::write(root.join("deck.json"), "{}").unwrap();
        let jpeg = |red: u8| {
            let mut out = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_pixel(8, 4, image::Rgb([red, 30, 30]))
                .write_to(&mut out, image::ImageFormat::Jpeg)
                .unwrap();
            let mut bytes = out.into_inner();
            // Shown a quarter turn round, as phones store what they hold upright.
            let turned = b"\xff\xe1\0\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
            bytes.splice(2..2, turned.iter().copied());
            bytes
        };
        let kept = save(root, "../My Photo (1).JPG", jpeg(200)).unwrap();
        assert_eq!(kept, json!({ "src": "assets/my-photo-1.jpeg", "width": 4.0, "height": 8.0 }));
        let bytes = std::fs::read(root.join("assets/my-photo-1.jpeg")).unwrap();
        assert!(!bytes.windows(4).any(|w| w == b"Exif"));

        // Another picture by that name gets a number; the same one again is the same file.
        let other = save(root, "my-photo-1.jpg", jpeg(20)).unwrap();
        assert_eq!(other["src"], "assets/my-photo-1-2.jpeg");
        assert_eq!(save(root, "my photo 1.jpg", jpeg(20)).unwrap()["src"], other["src"]);
        assert_eq!(std::fs::read_dir(root.join("assets")).unwrap().count(), 2);

        assert!(save(root, "a.txt", b"hello".to_vec()).unwrap_err().contains("is not a PNG"));
        #[cfg(unix)]
        {
            let away = tempfile::tempdir().unwrap();
            std::fs::remove_dir_all(root.join("assets")).unwrap();
            std::os::unix::fs::symlink(away.path(), root.join("assets")).unwrap();
            assert!(save(root, "a.jpg", jpeg(1)).unwrap_err().contains("outside"));
        }
    }

    #[test]
    fn files_go_from_deck_to_deck_and_only_the_ones_slides_read() {
        let dir = tempfile::tempdir().unwrap();
        let deck = |name: &str| {
            let folder = dir.path().join(name);
            std::fs::create_dir_all(folder.join("data")).unwrap();
            std::fs::write(folder.join("deck.json"), "{}").unwrap();
            folder
        };
        let (a, b) = (deck("a.deck"), deck("b.deck"));
        std::fs::write(a.join("data/hours.csv"), "q,h\nQ1,4\n").unwrap();
        std::fs::write(b.join("data/hours.csv"), "q,h\nQ1,5\n").unwrap();
        std::fs::create_dir(a.join("diagrams")).unwrap();
        std::fs::write(a.join("diagrams/flow.jsx"), "x").unwrap();
        std::fs::write(a.join("app.bin"), [0xff, 0]).unwrap();
        std::fs::write(a.join("data/DAYS.CSV"), "q,d\nQ1,9\n").unwrap();
        let ask = |files: &[&str]| {
            let files: Vec<String> = files.iter().map(|f| f.to_string()).collect();
            copy(&a, &b, &files).unwrap()
        };
        let brought =
            ask(&["data/hours.csv", "data/DAYS.CSV", "diagrams/flow.jsx", "app.bin", "../c.csv"]);
        assert_eq!(
            brought["files"],
            json!({ "data/hours.csv": "data/hours-2.csv", "data/DAYS.CSV": "data/DAYS.CSV", "diagrams/flow.jsx": "diagrams/flow.jsx" })
        );
        assert_eq!(brought["missing"].as_array().unwrap().len(), 2);
        // Again, they are there.
        assert_eq!(ask(&["data/hours.csv"])["files"]["data/hours.csv"], "data/hours-2.csv");
        assert!(copy(&a, dir.path(), &[]).is_err());
    }

    #[test]
    fn an_svg_has_the_size_exports_draw_it_at() {
        let svg = |sides: &str| {
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {sides} viewBox="0 0 1000 500"/>"#)
        };
        let size = |sides: &str| {
            let info = examine(svg(sides).as_bytes()).unwrap();
            (info.width, info.height)
        };
        assert_eq!(size(""), (1000.0, 500.0));
        assert_eq!(size(r#"width="200""#), (200.0, 500.0));
        assert_eq!(size(r#"width="2in" height="1in""#), (192.0, 96.0));
    }
}
