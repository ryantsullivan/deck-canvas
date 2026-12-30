//! The brand packs this engine can draw with: the neutral one, the brand kits installed as plugins,
//! and the folders the person names. A pack folder holds `pack.json`, and beside it `tokens.json`
//! and `fonts/`; a design system folder without `pack.json` is read by its tokens.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use canvas_engine::axum::http::{StatusCode, header};
use canvas_engine::axum::response::{IntoResponse, Response};
use canvas_engine::kits::{self, FoundKits, Kit, KitSearch, KitSource};
use canvas_engine::{EngineConfig, Fonts, ToolError};
use deck_export::pptx_template::Template;
use deck_export::svg::FALLBACK;
use deck_model::Deck;
use deck_model::design::{self, Design};
use deck_model::pack::Pack;
use resvg::usvg::fontdb;
use serde_json::{Value, json};

use crate::shelf::{Stamp, files_of, files_of_kit, stamp};

/// The name of the pack that ships with the plugin.
pub const NEUTRAL: &str = "neutral";

/// The folder of a project that holds packs of its own.
pub const OWN: &str = "packs";

/// The biggest font file read, in bytes.
const MAX_FONT: u64 = 20 * 1024 * 1024;

/// One face of a pack's font files.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
    pub path: PathBuf,
}

impl Face {
    /// The file's name, which the page asks for it by.
    fn file(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
}

/// A pack that was read, with its font files.
#[derive(Debug)]
pub struct Found {
    pub pack: Pack,
    pub faces: Vec<Face>,
    /// The PowerPoint file exports start from.
    pub template: Option<PathBuf>,
}

/// A font file in use: every renderer draws the family with it, whichever pack a deck has.
#[derive(Debug)]
struct FontFile {
    face: Face,
    /// When the file was last changed, in milliseconds, as it was read.
    changed: u128,
    /// The pack that ships it.
    pack: String,
}

/// Every pack found, by name.
#[derive(Debug, Default)]
pub struct Packs {
    found: BTreeMap<String, Found>,
    /// Why a pack cannot be used, by the name it was given or its folder's.
    faulty: BTreeMap<String, String>,
    /// The fonts the neutral pack ships, which stay when another pack takes its name.
    shipped: Option<Vec<Face>>,
    /// One set of files for each family, by lowercase family name.
    fonts: BTreeMap<String, Vec<FontFile>>,
    /// The folders that hold a pack this version cannot use, and why.
    pub problems: Vec<String>,
    /// Where they were read from.
    pub places: Places,
    /// The files in the person's own folders, as they were then.
    pub(crate) stamp: Stamp,
}

/// The pack a deck is drawn with.
#[derive(Clone, Debug)]
pub struct Chosen {
    pub pack: Arc<Pack>,
    /// Why it is not the pack the deck names, when it is not.
    pub problem: Option<String>,
}

/// Where packs come from. A later one wins over an earlier one of the same name.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// The folders that ship with the plugin.
    pub shipped: Vec<PathBuf>,
    /// The brand kits installed beside it.
    pub kits: FoundKits,
    /// How they were found, to look again when the project's own kits change.
    pub search: Option<KitSearch>,
    /// The project's own `packs/` folder, and the folders the person names in the
    /// `DECK_CANVAS_PACKS` setting, the way `PATH` does.
    pub own: Vec<PathBuf>,
    /// The project, whose own packs may come from someone else and so read nothing outside it.
    pub project: Option<PathBuf>,
}

impl Places {
    /// Every place on this machine, for the project in `root`.
    pub fn find(root: &Path) -> Places {
        let mut config =
            EngineConfig::from_env("deck-canvas", env!("CARGO_PKG_VERSION"), "packs", 0);
        config.root = root.to_path_buf();
        let own = std::env::var_os("DECK_CANVAS_PACKS").unwrap_or_default();
        let search = KitSearch::from_env(&config);
        Places {
            project: Some(root.to_path_buf()),
            shipped: shipped(),
            kits: kits::discover(&search),
            search: Some(search),
            own: std::iter::once(root.join(OWN))
                .chain(
                    std::env::split_paths(&own)
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(|p| root.join(p)),
                )
                .collect(),
        }
    }

    /// Whether a local kit that could not be used has changed. Its `kit.json` can be right, and
    /// only a file that it names missing.
    pub(crate) fn mended(&self) -> bool {
        self.kits.problems.iter().any(|bad| bad.source == KitSource::Local)
            && self.again().kits.problems != self.kits.problems
    }

    /// The same places with the brand kits that are there now.
    fn again(&self) -> Places {
        let kits = self.search.as_ref().map_or_else(|| self.kits.clone(), kits::discover);
        Places { kits, ..self.clone() }
    }
}

/// The packs that ship with the plugin: `packs/` beside its `scripts/`, or in a checkout the
/// repository's own.
pub fn shipped() -> Vec<PathBuf> {
    let beside = std::env::current_exe().ok();
    let beside = beside.and_then(|e| Some(e.parent()?.parent()?.join("packs")));
    let checkout = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let found = beside.into_iter().chain([checkout]).find(|d| d.is_dir());
    found.into_iter().collect()
}

impl Packs {
    /// Read every pack in these places.
    pub fn read(places: &Places) -> Packs {
        // Taken first, so a change made while the packs are read is not missed.
        let stamp = stamp(places);
        let places = &places.again();
        let mut out = Packs { places: places.clone(), stamp, ..Packs::default() };
        out.add_all(&places.shipped);
        let settings = &places.kits.settings;
        out.problems.extend(settings.problems.iter().cloned());
        let versions = places.kits.kits.iter().map(|k| settings.version_problem(&k.id, &k.version));
        out.problems.extend(versions.flatten());
        for kit in &places.kits.kits {
            out.add_kit(kit);
        }
        for bad in &places.kits.problems {
            let name = bad.id.clone().unwrap_or_else(|| bad.name.clone());
            out.fault(name, &format!("The brand kit `{}`", bad.name), &bad.errors);
        }
        out.add_all(&places.own);
        out.choose_fonts();
        out
    }

    /// Read folders that each are a pack, or hold some.
    fn add_all(&mut self, folders: &[PathBuf]) {
        for folder in folders {
            let pack = |folder: &Path| folder.join("pack.json").is_file();
            let own = is_pack(folder);
            if own {
                self.add(folder);
            }
            if pack(folder) {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(folder) else { continue };
            let mut inside: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            inside.sort();
            // Beside tokens that packs share, only a `pack.json` makes a folder a pack.
            inside
                .iter()
                .filter(|p| if own { pack(p) } else { is_pack(p) })
                .for_each(|p| self.add(p));
        }
    }

    fn add(&mut self, folder: &Path) {
        let project = self.places.project.as_ref().filter(|p| folder.starts_with(p.join(OWN)));
        let within = project.map_or(Ok(()), |project| within(folder, project));
        match within.and_then(|()| read_pack(folder, &Design::default())) {
            Ok(pack) => {
                let faces = faces(&folder.join("fonts"));
                if pack.name == NEUTRAL && self.shipped.is_none() {
                    self.shipped = Some(faces.clone());
                }
                self.keep(pack, faces, template(folder));
            }
            Err(problems) => {
                let what = format!("The pack in {}", folder.display());
                self.fault(stated_name(folder), &what, &problems);
            }
        }
    }

    /// Add a brand kit: its tokens over the neutral pack, and the deck files it may bring over
    /// both. The kit says what the pack is called and which version it is.
    fn add_kit(&mut self, kit: &Kit) {
        // The neutral pack is no brand's to change for everyone.
        if kit.id == NEUTRAL {
            return;
        }
        let what = format!("The brand kit `{}`", kit.id);
        let own = kit.canvases.get("deck").map(|path| kit.dir.join(path));
        // A kit the project names in its settings may come from someone else, as its packs may.
        let theirs = self.places.kits.settings.dev.iter().any(|dev| kit.dir.starts_with(dev));
        if let Some(project) = self.places.project.as_ref().filter(|_| theirs) {
            let files = files_of_kit(kit);
            if let Some(file) = outside(files, &kit.dir, project) {
                let why = format!("`{file}` is outside the project.");
                return self.fault(kit.id.clone(), &what, &[why]);
            }
        }
        if let Some(folder) = own.as_ref().filter(|p| !is_pack(p)) {
            let folder = crate::slashed(folder.strip_prefix(&kit.dir).unwrap_or(folder));
            let why = format!("Its `canvases.deck` folder `{folder}` has no `pack.json`.");
            return self.fault(kit.id.clone(), &what, &[why]);
        }
        let read = kit_tokens(kit).and_then(|look| match &own {
            Some(folder) => read_pack(folder, &look),
            None => Ok(Pack::neutral().in_design(&look)),
        });
        let mut pack = match read {
            Ok(pack) => pack,
            Err(problems) => return self.fault(kit.id.clone(), &what, &problems),
        };
        pack.name.clone_from(&kit.id);
        pack.label.clone_from(&kit.label);
        pack.version.clone_from(&kit.version);
        let mut files: Vec<Face> =
            own.iter().flat_map(|folder| faces(&folder.join("fonts"))).collect();
        // A family the deck folder ships is drawn with those files alone.
        let mut shared = faces(&kit.dir.join("fonts"));
        shared.retain(|s| !files.iter().any(|f| f.family.eq_ignore_ascii_case(&s.family)));
        files.append(&mut shared);
        self.keep(pack, files, own.as_deref().and_then(template));
    }

    fn keep(&mut self, pack: Pack, faces: Vec<Face>, template: Option<PathBuf>) {
        self.faulty.remove(&pack.name);
        self.found.insert(pack.name.clone(), Found { pack, faces, template });
    }

    fn fault(&mut self, name: String, what: &str, problems: &[String]) {
        let why = problems.join(" ");
        self.problems.push(format!("{what} cannot be used: {why}"));
        // The neutral pack always works, whoever else takes its name.
        if name != NEUTRAL {
            self.faulty.insert(name, why);
        }
    }

    /// Settle which files draw each family. A family is the same everywhere, so when two packs
    /// ship one, the neutral pack's files are used, or else those of the first pack by name.
    fn choose_fonts(&mut self) {
        let shipped = self.shipped.iter().map(|faces| (NEUTRAL, faces));
        let rest = self.found.values().map(|f| (f.pack.name.as_str(), &f.faces));
        let mut fonts: BTreeMap<String, Vec<FontFile>> = BTreeMap::new();
        for (pack, faces) in shipped.chain(rest) {
            let mut own: BTreeMap<String, Vec<FontFile>> = BTreeMap::new();
            for face in faces {
                let changed = std::fs::metadata(&face.path).and_then(|m| m.modified()).ok();
                let changed = changed.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
                let file = FontFile {
                    face: face.clone(),
                    changed: changed.unwrap_or_default().as_millis(),
                    pack: pack.to_string(),
                };
                own.entry(face.family.to_lowercase()).or_default().push(file);
            }
            for (family, files) in own {
                let Some(used) = fonts.get(&family) else {
                    fonts.insert(family, files);
                    continue;
                };
                let bytes = |f: &FontFile| std::fs::read(&f.face.path).ok();
                let same = |f: &FontFile| {
                    let face = |g: &&FontFile| {
                        (g.face.weight, g.face.italic) == (f.face.weight, f.face.italic)
                    };
                    used.iter().find(face).is_some_and(|g| bytes(g) == bytes(f))
                };
                if !files.iter().all(same) {
                    self.problems.push(format!(
                        "The packs `{}` and `{pack}` ship different files of the font {}; those of `{}` are used.",
                        used[0].pack, files[0].face.family, used[0].pack
                    ));
                }
            }
        }
        // The renderers match a family by its exact name, so a pack takes the files' spelling.
        for found in self.found.values_mut() {
            for named in [&mut found.pack.theme.heading_font, &mut found.pack.theme.body_font] {
                // The web build of a variable font has a name of its own, such as `Inter Variable`,
                // which the files people install mostly do not.
                if let Some(plain) = named.strip_suffix(" Variable")
                    && !fonts.contains_key(&named.to_lowercase())
                {
                    *named = plain.to_string();
                }
                if let Some(files) = fonts.get(&named.to_lowercase()) {
                    named.clone_from(&files[0].face.family);
                }
            }
        }
        self.fonts = fonts;
        // Text is measured on the same files.
        for bytes in self.files() {
            deck_model::fonts::add(&bytes);
        }
    }

    pub fn get(&self, name: &str) -> Option<&Found> {
        self.found.get(name)
    }

    /// Every pack there is, by name.
    pub fn all(&self) -> impl Iterator<Item = &Pack> {
        let built_in = (!self.found.contains_key(NEUTRAL)).then(Pack::neutral);
        built_in.into_iter().chain(self.found.values().map(|f| &f.pack))
    }

    /// The pack of this name, or why there is none and which there are.
    pub fn pick(&self, name: &str) -> Result<Chosen, ToolError> {
        let chosen = self.named(name);
        if self.has(name) {
            return Ok(chosen);
        }
        let why = match self.faulty.get(name) {
            Some(why) => format!("The brand pack `{name}` cannot be used. {why}"),
            None => format!("The brand pack `{name}` is not installed."),
        };
        Err(ToolError::new(format!("{why} Installed packs: {}.", self.names().join(", "))))
    }

    /// When a deck was built on another version of its pack than the one installed, a sentence
    /// that says so.
    pub fn moved_on(&self, deck: &Deck) -> Option<String> {
        let (name, was) = (&deck.pack.name, deck.pack.version.as_deref()?);
        let now = &self.all().find(|p| p.name == *name)?.version;
        match order(was, now)? {
            Ordering::Equal => None,
            Ordering::Less => Some(format!(
                "The deck was built on version {was} of the pack `{name}`, and {now} is installed and draws it now. Look its slides over, then record the new version with `set_pack`."
            )),
            Ordering::Greater => Some(format!(
                "The deck was built on version {was} of the pack `{name}`, which is newer than the {now} installed here, so it may look different. Update the kit's plugin."
            )),
        }
    }

    /// Whether a deck can be drawn in the pack of this name.
    pub fn has(&self, name: &str) -> bool {
        name == NEUTRAL || self.found.contains_key(name)
    }

    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.found.keys().map(String::as_str).collect();
        if !names.contains(&NEUTRAL) {
            names.insert(0, NEUTRAL);
        }
        names
    }

    /// The pack a deck names, or the neutral one when it is not installed.
    pub fn of(&self, deck: &Deck) -> Chosen {
        self.named(&deck.pack.name)
    }

    pub fn named(&self, name: &str) -> Chosen {
        let neutral = || Arc::new(Pack::neutral().clone());
        match self.get(name) {
            Some(found) => {
                // A later copy was meant to win over the one that was found.
                let problem = self.faulty.get(name).map(|why| {
                    format!(
                        "A later copy of the brand pack `{name}` cannot be used, so an earlier one is drawn. {why}"
                    )
                });
                Chosen { pack: Arc::new(found.pack.clone()), problem }
            }
            None if name == NEUTRAL => Chosen { pack: neutral(), problem: None },
            None => {
                let problem = match self.faulty.get(name) {
                    Some(why) => format!(
                        "The deck's brand pack `{name}` cannot be used, so it is drawn with the neutral pack. {why}"
                    ),
                    None => format!(
                        "The deck's brand pack `{name}` is not installed, so it is drawn with the neutral pack."
                    ),
                };
                Chosen { pack: neutral(), problem: Some(problem) }
            }
        }
    }

    /// The PowerPoint template of a pack, and what is wrong when it has one that cannot be used.
    pub fn template(&self, name: &str) -> Result<Option<Template>, String> {
        let Some(file) = self.get(name).and_then(|f| f.template.as_ref()) else { return Ok(None) };
        let read = std::fs::read(file).map_err(|e| format!("could not be read: {e}"));
        read.and_then(|bytes| Template::read(&bytes)).map(Some)
    }

    /// The font faces in use: the family in lower case, the weight and whether it is italic.
    pub(crate) fn faces(&self) -> BTreeSet<(String, u16, bool)> {
        let files = self.fonts.values().flatten().map(|f| &f.face);
        files.map(|f| (f.family.to_lowercase(), f.weight, f.italic)).collect()
    }

    /// The font files in use.
    fn files(&self) -> impl Iterator<Item = Vec<u8>> {
        let files: BTreeSet<&PathBuf> =
            self.fonts.values().flatten().map(|f| &f.face.path).collect();
        files.into_iter().filter_map(|f| std::fs::read(f).ok())
    }

    /// The pack as pictures, PDFs and HTML files draw it. Arial has widths to measure on but no
    /// file to draw with, so unless a pack ships one its text is set in Inter there.
    pub fn drawn(&self, pack: &Arc<Pack>) -> Arc<Pack> {
        let lacks = |font: &str| {
            font.eq_ignore_ascii_case("arial") && !self.fonts.contains_key(&font.to_lowercase())
        };
        if !lacks(&pack.theme.heading_font) && !lacks(&pack.theme.body_font) {
            return pack.clone();
        }
        let mut drawn = Pack::clone(pack);
        for font in [&mut drawn.theme.heading_font, &mut drawn.theme.body_font] {
            if lacks(font) {
                *font = FALLBACK.to_string();
            }
        }
        Arc::new(drawn)
    }

    /// The fonts a pack names and no pack ships. Pictures draw their text in Inter, so a computer
    /// that has the real font may break lines elsewhere.
    pub fn missing_fonts(&self, pack: &Pack) -> Option<String> {
        let mut missing = vec![&pack.theme.heading_font, &pack.theme.body_font];
        missing.dedup();
        missing.retain(|font| !self.fonts.contains_key(&font.to_lowercase()));
        let names: Vec<String> = missing.iter().map(|font| format!("`{font}`")).collect();
        (!names.is_empty()).then(|| {
            format!(
                "The pack names {} without a font file decks can use (`.ttf` or `.otf`), so pictures, PDF and HTML files draw that text in Inter.",
                names.join(" and ")
            )
        })
    }

    /// The fonts of every pack, for pictures of slides and exports. The machine's own fonts are
    /// never used, so a slide looks the same wherever it is drawn; text in a family no pack ships
    /// falls back to Inter.
    pub fn fonts(&self) -> Fonts {
        let mut fonts = Fonts::new();
        self.files().for_each(|bytes| fonts.load_data(bytes));
        fonts.set_fallback(FALLBACK);
        fonts
    }

    /// `GET /api/deck/packs`: the packs to pick from, each with the colours that show it best.
    pub fn list(&self) -> Value {
        let one = |p: &Pack| {
            let mut colors = vec![&p.theme.background, &p.theme.text, &p.theme.accent];
            colors.extend(p.theme.series.iter().skip(1).take(3));
            json!({ "name": p.name, "label": p.label, "version": p.version, "colors": colors })
        };
        self.all().map(one).collect()
    }

    /// `GET /api/deck/pack?name=<pack>&stamp=<stamp>`: the pack for the page, with the address of
    /// each font face. A page that gives the stamp of what it has gets only that when nothing
    /// changed.
    pub fn answer(&self, q: &HashMap<String, String>) -> Value {
        let mut whole = self.whole(q);
        let mut hasher = DefaultHasher::new();
        whole.to_string().hash(&mut hasher);
        let stamp = json!(format!("{:016x}", hasher.finish()));
        if q.get("stamp").is_some_and(|known| stamp == json!(known)) {
            return json!({ "stamp": stamp });
        }
        whole["stamp"] = stamp;
        whole
    }

    fn whole(&self, q: &HashMap<String, String>) -> Value {
        let name = q.get("name").map_or(NEUTRAL, String::as_str);
        let chosen = self.named(name);
        // The families it names, whichever pack ships them, its own others, and the fallback.
        let theme = &chosen.pack.theme;
        let own = self.get(&chosen.pack.name).map_or(&[][..], |f| &f.faces);
        let families: BTreeSet<String> = own
            .iter()
            .map(|f| &f.family)
            .chain([&theme.heading_font, &theme.body_font, &FALLBACK.to_string()])
            .map(|family| family.to_lowercase())
            .collect();
        let faces: Vec<Value> = families
            .iter()
            .filter_map(|family| self.fonts.get(family))
            .flatten()
            .map(|FontFile { face: f, changed, .. }| {
                let query = |s: &str| s.bytes().map(escape).collect::<String>();
                // A file that is replaced has another address, so a page reads it again.
                let href = format!(
                    "/api/deck/font?family={}&file={}&v={changed}",
                    query(&f.family),
                    query(&f.file())
                );
                json!({ "family": f.family, "weight": f.weight, "italic": f.italic, "href": href })
            })
            .collect();
        json!({ "pack": *chosen.pack, "faces": faces, "problem": chosen.problem })
    }

    /// `GET /api/deck/font?family=<family>&file=<file>`: a font file in use.
    pub fn font(&self, q: &HashMap<String, String>) -> Response {
        let files = q.get("family").and_then(|family| self.fonts.get(&family.to_lowercase()));
        // Only a file that was read as a font is given out.
        let path = files
            .and_then(|l| l.iter().find(|f| Some(&f.face.file()) == q.get("file")))
            .map(|f| &f.face.path);
        match path.and_then(|p| std::fs::read(p).ok()) {
            Some(bytes) => {
                let kind = if bytes.starts_with(b"OTTO") { "font/otf" } else { "font/ttf" };
                ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "max-age=3600")], bytes)
                    .into_response()
            }
            None => StatusCode::NOT_FOUND.into_response(),
        }
    }
}

/// Compare two version numbers such as `1.2.0`; none when either is not one.
fn order(a: &str, b: &str) -> Option<Ordering> {
    let parts = |v: &str| -> Option<Vec<u64>> {
        // What follows a hyphen or a plus names a build, not a version of the look.
        v.split(['-', '+']).next()?.split('.').map(|n| n.parse().ok()).collect()
    };
    let (mut a, mut b) = (parts(a)?, parts(b)?);
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    Some(a.cmp(&b))
}

/// A byte of a query value, written so that any file name survives.
fn escape(b: u8) -> String {
    if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
        char::from(b).to_string()
    } else {
        format!("%{b:02X}")
    }
}

/// The name a pack that cannot be used gives itself, or its folder's.
fn stated_name(folder: &Path) -> String {
    std::fs::read_to_string(folder.join("pack.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|pack| pack["name"].as_str().map(String::from))
        .or_else(|| Some(plain_name(&folder.file_name()?.to_string_lossy())))
        .unwrap_or_default()
}

/// Whether a folder holds a pack, or a design system that can stand for one.
fn is_pack(folder: &Path) -> bool {
    ["pack.json", "tokens.json", "tokens.css"].iter().any(|f| folder.join(f).is_file())
}

/// Refuse a pack with a file that is a link out of the project.
fn within(folder: &Path, project: &Path) -> Result<(), Vec<String>> {
    let Some(file) = outside(files_of(folder), folder, project) else { return Ok(()) };
    Err(vec![format!(
        "`{file}` is outside the project. To use a pack from elsewhere, name its folder in the `DECK_CANVAS_PACKS` setting."
    )])
}

/// The first of these files that is really outside the project, as it is named in `folder`.
fn outside(
    files: impl IntoIterator<Item = PathBuf>,
    folder: &Path,
    project: &Path,
) -> Option<String> {
    let project = project.canonicalize().ok();
    let file = files.into_iter().find(|file| {
        file.canonicalize().is_ok_and(|real| project.as_ref().is_none_or(|p| !real.starts_with(p)))
    })?;
    Some(crate::slashed(file.strip_prefix(folder).unwrap_or(&file)))
}

/// The PowerPoint template in a pack's folder.
fn template(folder: &Path) -> Option<PathBuf> {
    Some(folder.join("template.pptx")).filter(|file| file.is_file())
}

/// The most of a `reviewer.md` that is passed on, in characters.
const MAX_REVIEWER: usize = 8000;

/// Read a pack folder over the neutral pack and the look of its kit: its look, its rules and what its reviewer looks for.
fn read_pack(folder: &Path, under: &Design) -> Result<Pack, Vec<String>> {
    let mut pack = read_look(folder, under)?;
    let rules = folder.join("rules.json");
    if rules.exists() {
        let text = std::fs::read_to_string(rules)
            .map_err(|e| vec![format!("`rules.json` could not be read: {e}.")])?;
        pack.rules = pack.rules.with(&text).map_err(|e| vec![e])?;
    }
    let reviewer = match std::fs::read_to_string(folder.join("reviewer.md")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        read => read.map_err(|e| vec![format!("`reviewer.md` could not be read: {e}.")])?,
    };
    pack.reviewer = Some(reviewer.trim().chars().take(MAX_REVIEWER).collect::<String>())
        .filter(|text| !text.is_empty());
    Ok(pack)
}

/// The colours, fonts, layouts and targets of a pack folder, in the colours and fonts of the design system it may hold: `tokens.json` or `tokens.css`, a `README.md` and `fonts/`.
fn read_look(folder: &Path, under: &Design) -> Result<Pack, Vec<String>> {
    let text = |name: &str| {
        std::fs::read_to_string(folder.join(name))
            .map_err(|e| vec![format!("`{name}` could not be read: {e}.")])
    };
    let has = |name: &str| folder.join(name).is_file();
    let json = if has("tokens.json") { Some(text("tokens.json")?) } else { None };
    let tokens = match &json {
        Some(json) => serde_json::from_str(json)
            .map_err(|e| vec![format!("`tokens.json` could not be read: {e}.")])?,
        None if has("tokens.css") => design::css(&text("tokens.css")?),
        None => Value::Null,
    };
    let own = design::read(&tokens);
    let silent = own.is_empty();
    let look = Pack::neutral().in_design(&own.over(under));
    if has("pack.json") {
        return look.with(&text("pack.json")?, json.as_deref());
    }
    if silent {
        return Err(vec!["Its tokens name no color or font a slide uses, such as `text`, `accent` or `font.body`.".into()]);
    }
    let mut pack = look;
    pack.name = plain_name(&folder.file_name().unwrap_or_default().to_string_lossy());
    if pack.name.is_empty() {
        return Err(vec!["Its folder's name has no letters or digits to name it by.".into()]);
    }
    let readme = text("README.md").unwrap_or_default();
    let label = readme.lines().find_map(|l| l.strip_prefix("# "));
    pack.label = label.map_or_else(|| pack.name.clone(), |l| l.trim().to_string());
    pack.version = "0.0.0".into();
    Ok(pack)
}

/// A folder's name as a pack may be called: lowercase letters, digits and hyphens.
fn plain_name(name: &str) -> String {
    let lower = name.to_lowercase();
    let words = lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
    words.collect::<Vec<_>>().join("-").chars().take(64).collect()
}

/// The look in a kit's light and base tokens.
fn kit_tokens(kit: &Kit) -> Result<Design, Vec<String>> {
    let read = |theme: &str| -> Result<Value, Vec<String>> {
        let Some(file) = kit.tokens.get(theme) else { return Ok(Value::Null) };
        let text = std::fs::read_to_string(kit.dir.join(file)).map_err(|e| e.to_string());
        text.and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()))
            .map_err(|e| vec![format!("`{file}` could not be read: {e}.")])
    };
    // In this order, a light token wins over a base one.
    let all = json!({ "light": read("light")?, "theme": read("base")? });
    Ok(design::read(&all))
}

/// The faces of the TrueType and OpenType files in a folder. Slides use one width of a family, the
/// normal one where there is one, so its condensed and expanded files are left out.
fn faces(folder: &Path) -> Vec<Face> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
        let small = entry.metadata().is_ok_and(|m| m.is_file() && m.len() <= MAX_FONT);
        if !small || !["ttf", "otf"].contains(&ext.to_ascii_lowercase().as_str()) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let mut db = fontdb::Database::new();
        db.load_font_data(bytes);
        out.extend(db.faces().filter_map(|f| {
            let face = Face {
                family: f.families.first()?.0.clone(),
                weight: f.weight.0,
                italic: f.style != fontdb::Style::Normal,
                path: path.clone(),
            };
            Some((f.stretch.to_number(), face))
        }));
    }
    let mut out = one_width(out);
    out.sort_by(|a, b| (&a.family, a.weight, a.italic).cmp(&(&b.family, b.weight, b.italic)));
    out
}

/// The faces of the width nearest to normal (5) in each family.
fn one_width(faces: Vec<(u16, Face)>) -> Vec<Face> {
    let mut widths: BTreeMap<String, u16> = BTreeMap::new();
    let far = |width: u16| (width.abs_diff(5), width);
    for (width, face) in &faces {
        let used = widths.entry(face.family.to_lowercase()).or_insert(*width);
        if far(*width) < far(*used) {
            *used = *width;
        }
    }
    let used = |(width, face): &(u16, Face)| widths[&face.family.to_lowercase()] == *width;
    faces.into_iter().filter(used).map(|(_, face)| face).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(folder: &Path) -> Places {
        Places { own: vec![folder.to_path_buf()], ..Places::default() }
    }

    fn pack(root: &Path, name: &str, body: &str) {
        std::fs::create_dir_all(root.join(name)).unwrap();
        std::fs::write(root.join(name).join("pack.json"), body).unwrap();
    }

    #[test]
    fn packs_are_found_by_name_and_bad_ones_say_why() {
        let dir = tempfile::tempdir().unwrap();
        pack(dir.path(), "a", r#"{"deckPack":1,"name":"larkspur","version":"1.2.0"}"#);
        pack(dir.path(), "b", r#"{"deckPack":9,"name":"later"}"#);
        std::fs::create_dir(dir.path().join("empty")).unwrap();
        let packs = Packs::read(&own(dir.path()));
        assert_eq!(packs.names(), ["neutral", "larkspur"]);
        assert_eq!(packs.problems.len(), 1);
        assert!(packs.problems[0].contains("deckPack"), "{:?}", packs.problems);
        let later = packs.named("later").problem.unwrap();
        assert!(later.contains("cannot be used") && later.contains("deckPack"), "{later}");
        assert_eq!(packs.named("larkspur").pack.version, "1.2.0");
        let missing = packs.named("other");
        assert_eq!(missing.pack.name, NEUTRAL);
        assert!(missing.problem.unwrap().contains("`other` is not installed"));
        assert!(packs.named(NEUTRAL).problem.is_none());
        // A later copy that cannot be used does not go unsaid.
        pack(dir.path(), "z", r#"{"deckPack":9,"name":"larkspur"}"#);
        let packs = Packs::read(&own(dir.path()));
        let chosen = packs.named("larkspur");
        assert_eq!(chosen.pack.version, "1.2.0");
        assert!(chosen.problem.unwrap().contains("later copy"));
        assert!(packs.has("larkspur") && packs.has(NEUTRAL) && !packs.has("later"));
        let mut pack = Pack::neutral().clone();
        pack.theme.heading_font = "Lark Serif".into();
        pack.theme.body_font = "Arial".into();
        let said = packs.missing_fonts(&pack).unwrap();
        assert!(said.contains("names `Lark Serif` and `Arial` without"), "{said}");
        // Pictures set Arial in the font they have; every other name falls back by itself.
        let drawn = packs.drawn(&Arc::new(pack)).theme.clone();
        assert_eq!((&*drawn.heading_font, &*drawn.body_font), ("Lark Serif", "Inter"));
        // One width of a family is used, the one nearest to normal.
        let face = |width, file: &str| {
            let family = if file == "only" { "Lark Narrow" } else { "Lark Serif" }.to_string();
            (width, Face { family, weight: 400, italic: false, path: file.into() })
        };
        let used = one_width(vec![face(3, "condensed"), face(5, "normal"), face(3, "only")]);
        assert_eq!(
            used.iter().map(|f| f.path.to_str().unwrap()).collect::<Vec<_>>(),
            ["normal", "only"]
        );
        // A folder that is a pack itself.
        assert!(Packs::read(&own(&dir.path().join("a"))).get("larkspur").is_some());
    }

    #[test]
    #[cfg(unix)]
    fn a_pack_of_the_project_reads_nothing_outside_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let packs = root.join(OWN);
        std::fs::create_dir_all(&packs).unwrap();
        pack(&packs, "lark", r#"{"deckPack":1,"name":"lark"}"#);
        std::fs::write(dir.path().join("private.txt"), "mine").unwrap();
        let read = |project: Option<PathBuf>| {
            Packs::read(&Places { own: vec![packs.clone()], project, ..Places::default() })
        };
        assert!(read(Some(root.clone())).has("lark"));
        std::os::unix::fs::symlink(dir.path().join("private.txt"), packs.join("lark/reviewer.md"))
            .unwrap();
        let found = read(Some(root.clone()));
        assert!(!found.has("lark"));
        assert!(found.problems[0].contains("`reviewer.md` is outside the project"));
        // The person named this folder, so its links are theirs.
        assert!(read(None).has("lark"));
    }

    #[test]
    fn the_page_gets_the_pack_and_only_its_font_files() {
        let packs = Packs::read(&Places { shipped: shipped(), ..Places::default() });
        let ask = |pairs: &[(&str, &str)]| {
            pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>()
        };
        let list = packs.list();
        assert_eq!(list[0]["name"], "neutral");
        assert!(list[0]["colors"].as_array().unwrap().len() > 3, "{list}");
        let out = packs.answer(&ask(&[("name", "neutral")]));
        assert_eq!(out["pack"]["name"], "neutral");
        assert_eq!(out["faces"].as_array().unwrap().len(), 3);
        let href = out["faces"][0]["href"].as_str().unwrap();
        assert!(
            href.starts_with("/api/deck/font?family=Inter&file=Inter-Regular.ttf&v="),
            "{href}"
        );
        let font = |file| packs.font(&ask(&[("family", "Inter"), ("file", file)])).status();
        assert_eq!(font("Inter-Bold.ttf"), StatusCode::OK);
        assert_eq!(font("OFL.txt"), StatusCode::NOT_FOUND);
        assert_eq!(font("../pack.json"), StatusCode::NOT_FOUND);
    }

    #[test]
    fn a_family_has_one_set_of_files_and_the_shipped_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        pack(dir.path(), "neutral", r##"{"deckPack":1,"name":"neutral"}"##);
        pack(dir.path(), "acme", r##"{"deckPack":1,"name":"acme","fonts":{"heading":"inter"}}"##);
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/neutral/fonts");
        std::fs::create_dir(dir.path().join("acme/fonts")).unwrap();
        // Another cut of a family the neutral pack ships.
        std::fs::copy(shipped.join("Inter-Bold.ttf"), dir.path().join("acme/fonts/Bold-again.ttf"))
            .unwrap();
        let from = Places { shipped: super::shipped(), ..own(dir.path()) };
        let packs = Packs::read(&from);
        assert!(packs.problems.is_empty(), "the same bytes are no conflict: {:?}", packs.problems);
        assert_eq!(packs.fonts().families(), ["Inter"]);
        assert_eq!(packs.named("acme").pack.theme.heading_font, "Inter");
        for name in ["neutral", "acme"] {
            let q = HashMap::from([("name".to_string(), name.to_string())]);
            let faces = packs.answer(&q)["faces"].clone();
            assert_eq!(faces.as_array().unwrap().len(), 3, "{name}: {faces}");
            assert!(!faces.to_string().contains("again"), "{faces}");
        }
        // A font that is only different in its bytes is reported.
        let mut bytes = std::fs::read(shipped.join("Inter-Regular.ttf")).unwrap();
        bytes.push(0);
        std::fs::write(dir.path().join("acme/fonts/Bold-again.ttf"), bytes).unwrap();
        let packs = Packs::read(&from);
        assert!(packs.problems[0].contains("those of `neutral` are used"), "{:?}", packs.problems);
    }

    /// An installed kit plugin with this version, and what is in its `canvases.deck` folder.
    fn kit(root: &Path, version: &str, deck: &[(&str, &str)]) -> Places {
        let write = |file: &str, text: &str| {
            let file = root.join("lark-brand/kit").join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        let mut own = json!({"canvasKit":1,"id":"lark","label":"Larkspur","version":version,
            "tokens":{"light":"tokens/light.json","dark":"tokens/dark.json","base":"tokens/base.json"}});
        write(
            "tokens/light.json",
            r##"{"color":{"accent":{"$value":"#0b5d4b"},"canvas":{"$value":"#f4f6f5"}}}"##,
        );
        write("tokens/base.json", r##"{"font":{"sans":{"$value":"Lark Sans"}}}"##);
        write("tokens/dark.json", r##"{"color":{"accent":{"$value":"#6fd0b4"}}}"##);
        if !deck.is_empty() {
            own["canvases"] = json!({"deck":"canvases/deck"});
            deck.iter().for_each(|(file, text)| write(&format!("canvases/deck/{file}"), text));
        }
        write("kit.json", &own.to_string());
        let search = KitSearch { local: Some(root.join("lark-brand")), ..KitSearch::default() };
        Places { shipped: super::shipped(), kits: kits::discover(&search), ..Places::default() }
    }

    /// The places of a project whose settings are `config`.
    fn project(root: &Path, config: &str) -> Places {
        std::fs::create_dir_all(root.join(".canvas")).unwrap();
        std::fs::write(root.join(".canvas/config.json"), config).unwrap();
        let search = KitSearch { root: Some(root.to_path_buf()), ..KitSearch::default() };
        let places = Places { project: Some(root.to_path_buf()), ..Places::default() };
        Places { search: Some(search), ..places }.again()
    }

    #[test]
    fn a_kit_of_the_project_reads_nothing_outside_it_and_shows_its_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let own = [("pack.json", r#"{"deckPack":1,"name":"lark"}"#)];
        kit(&root, "1.2.0", &own);
        let shelf = crate::shelf::Shelf::new(Packs::read(&project(
            &root,
            r#"{"kitDev":"lark-brand/kit"}"#,
        )));
        let accent = || shelf.fresh().named("lark").pack.theme.accent.clone();
        assert_eq!(accent(), "#0b5d4b");
        let light = root.join("lark-brand/kit/tokens/light.json");
        std::fs::write(&light, r##"{"color":{"accent":{"$value":"#123"}}}"##).unwrap();
        assert_eq!(accent().to_lowercase(), "#112233");

        // Neither a file nor a folder of it may lead out of the project.
        #[cfg(unix)]
        {
            std::fs::write(dir.path().join("private.txt"), "mine").unwrap();
            let reviewer = root.join("lark-brand/kit/canvases/deck/reviewer.md");
            std::os::unix::fs::symlink(dir.path().join("private.txt"), &reviewer).unwrap();
            let found = shelf.fresh();
            assert!(!found.has("lark"));
            let said = found.problems.join(" ");
            assert!(said.contains("`canvases/deck/reviewer.md` is outside the project"), "{said}");
            std::fs::remove_file(&reviewer).unwrap();
            assert!(shelf.fresh().has("lark"));
        }

        // A file that its `kit.json` names is missing for a while.
        let text = std::fs::read(&light).unwrap();
        std::fs::remove_file(&light).unwrap();
        assert!(!shelf.fresh().has("lark"));
        std::fs::write(&light, text).unwrap();
        assert!(shelf.fresh().has("lark"));

        // Switched off in the settings, it is gone.
        std::fs::write(root.join(".canvas/config.json"), "{}").unwrap();
        assert!(!shelf.fresh().has("lark"));
    }

    #[test]
    fn mistakes_in_the_projects_kit_settings_are_said() {
        let dir = tempfile::tempdir().unwrap();
        let said = |config: &str| Packs::read(&project(dir.path(), config)).problems.join(" ");
        assert!(said(r#"{"kit":"lark","locked":true,}"#).contains("is not valid JSON"));
        kit(dir.path(), "1.2.0", &[]);
        let old = said(r#"{"kit":"lark","kitVersions":"^2.0.0","kitDev":"lark-brand/kit"}"#);
        assert!(old.contains("accepts version ^2.0.0"), "{old}");
    }

    #[test]
    fn an_installed_kit_is_a_pack_with_or_without_deck_files() {
        let dir = tempfile::tempdir().unwrap();
        let packs = Packs::read(&kit(dir.path(), "1.2.0", &[]));
        let pack = packs.pick("lark").unwrap().pack;
        assert_eq!(
            (&*pack.label, &*pack.version, &*pack.theme.accent),
            ("Larkspur", "1.2.0", "#0b5d4b")
        );
        assert_eq!(pack.theme.background, "#ffffff", "the page behind the slides is not a slide");
        assert_eq!(pack.layouts.len(), Pack::neutral().layouts.len());

        let own = [
            (
                "pack.json",
                r#"{"deckPack":1,"name":"other","version":"9.0.0","density":{"titleLines":1}}"#,
            ),
            ("tokens.json", r##"{"color":{"muted":{"$value":"#606060"}}}"##),
        ];
        let packs = Packs::read(&kit(dir.path(), "1.3.0", &own));
        assert_eq!(packs.names(), ["lark", "neutral"], "the kit says what the pack is called");
        let pack = packs.pick("lark").unwrap().pack;
        assert_eq!((&*pack.version, pack.targets.title_lines), ("1.3.0", 1));
        assert_eq!((&*pack.theme.accent, &*pack.theme.body_font), ("#0b5d4b", "Lark Sans"));
        assert!(packs.missing_fonts(&pack).unwrap().contains("(`.ttf` or `.otf`)"));

        let gone = kit(dir.path(), "1.3.0", &[("notes.md", "None yet")]);
        std::fs::remove_file(dir.path().join("lark-brand/kit/canvases/deck/pack.json")).unwrap();
        std::fs::remove_file(dir.path().join("lark-brand/kit/canvases/deck/tokens.json")).unwrap();
        let problem = Packs::read(&gone).named("lark").problem.unwrap();
        assert!(problem.contains("`canvases/deck` has no `pack.json`"), "{problem}");

        // Nor does a kit that takes the neutral pack's name change what is said of it.
        let taken = Places {
            kits: FoundKits {
                problems: vec![kits::KitProblem {
                    source: kits::KitSource::Plugin,
                    name: "lark".into(),
                    id: Some(NEUTRAL.into()),
                    errors: vec!["Its version is not a number.".into()],
                }],
                ..FoundKits::default()
            },
            ..Places::default()
        };
        assert!(Packs::read(&taken).named(NEUTRAL).problem.is_none());

        // Tokens that cannot be read are not passed off as the neutral look.
        let broken = kit(dir.path(), "1.3.0", &[]);
        std::fs::write(dir.path().join("lark-brand/kit/tokens/light.json"), "{,}").unwrap();
        let problem = Packs::read(&broken).named("lark").problem.unwrap();
        assert!(problem.contains("`tokens/light.json` could not be read"), "{problem}");

        let packs = Packs::read(&kit(dir.path(), "soon", &own));
        let problem = packs.named("lark").problem.unwrap();
        assert!(problem.contains("cannot be used"), "{problem}");
    }

    #[test]
    fn a_design_system_folder_is_a_pack() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Lark Design");
        std::fs::create_dir_all(folder.join("fonts")).unwrap();
        std::fs::create_dir_all(folder.join("components")).unwrap();
        std::fs::write(folder.join("README.md"), "Notes\n# Larkspur design system\n").unwrap();
        let css = ":root { --primary: #5b3a86; --font-body: 'Inter Variable', sans-serif }";
        std::fs::write(folder.join("tokens.css"), css).unwrap();
        let packs = Packs::read(&own(dir.path()));
        let found = packs.pick("lark-design").unwrap().pack;
        assert_eq!((&*found.label, &*found.theme.accent), ("Larkspur design system", "#5b3a86"));
        assert_eq!(found.theme.body_font, "Inter");
        // The token file wins over the stylesheet, and a pack file over both.
        let tokens =
            r##"{"color":{"sea":{"$value":"#224466"},"accent":{"$value":"{color.sea}"}}}"##;
        std::fs::write(folder.join("tokens.json"), tokens).unwrap();
        let packs = Packs::read(&own(&folder));
        assert_eq!(packs.pick("lark-design").unwrap().pack.theme.accent, "#224466");
        pack(&folder, "", r#"{"deckPack":1,"name":"lark","density":{"words":120}}"#);
        let packs = Packs::read(&own(&folder));
        assert_eq!(packs.pick("lark").unwrap().pack.theme.accent, "#224466");
        // A role that is a fill in this system stays one when there is a `pack.json`.
        let fills = json!({"color":{"primary":{"$value":"#224466"},"accent":{"$value":"#f5f5f5"},
            "accentForeground":{"$value":"#111111"},"muted":{"$value":"#f5f5f5"},
            "muted-foreground":{"$value":"#666666"}}});
        std::fs::write(folder.join("tokens.json"), fills.to_string()).unwrap();
        let theme = Packs::read(&own(&folder)).pick("lark").unwrap().pack.theme.clone();
        assert_eq!((&*theme.accent, &*theme.muted), ("#224466", "#666666"));
        // Chart colours may point to others, and a pointer to nothing is said.
        let points = |to: &str| {
            let series =
                json!({"1":{"$value":"{color.sea}"},"2":{"$value":"#ff0000"},"3":{"$value":to}});
            let tokens = json!({"color":{"sea":{"$value":"#224466"},"series":series}});
            std::fs::write(folder.join("tokens.json"), tokens.to_string()).unwrap();
            Packs::read(&own(&folder)).pick("lark").map(|c| c.pack.theme.series.clone())
        };
        assert_eq!(points("{color.sea}").unwrap(), ["#224466", "#ff0000", "#224466"]);
        assert!(points("{color.gone}").unwrap_err().0.contains("`series.3`"));
        std::fs::remove_file(folder.join("pack.json")).unwrap();
        // Tokens that the packs inside share do not hide them.
        pack(&folder, "inside", r#"{"deckPack":1,"name":"inner"}"#);
        let packs = Packs::read(&own(&folder));
        assert_eq!(packs.names(), ["neutral", "inner", "lark-design"]);
        std::fs::write(folder.join("rules.json"), r#"{"lock":true,"phrases":["claims journey"]}"#)
            .unwrap();
        std::fs::write(folder.join("reviewer.md"), "\nIs the ask on the first page?\n").unwrap();
        let packs = Packs::read(&own(&folder));
        let pack = packs.pick("lark-design").unwrap().pack;
        assert!(pack.rules.lock && pack.rules.phrases.iter().any(|p| p == "claims journey"));
        assert_eq!(pack.reviewer.as_deref(), Some("Is the ask on the first page?"));
        std::fs::write(folder.join("tokens.json"), "{}").unwrap();
        let packs = Packs::read(&own(&folder));
        assert!(packs.pick("lark-design").unwrap_err().0.contains("name no color or font"));
    }

    #[test]
    fn a_deck_says_when_its_pack_has_moved_on() {
        let dir = tempfile::tempdir().unwrap();
        pack(dir.path(), "a", r#"{"deckPack":1,"name":"lark","version":"1.10.0"}"#);
        let packs = Packs::read(&own(dir.path()));
        let mut deck = Deck::new("D", "lark");
        assert_eq!(packs.moved_on(&deck), None, "a deck that records no version says nothing");
        let mut on = |v: &str| {
            deck.pack.version = Some(v.into());
            packs.moved_on(&deck)
        };
        assert!(on("1.9.2").unwrap().contains("1.10.0 is installed"));
        assert!(on("2.0.0").unwrap().contains("newer than the 1.10.0"));
        assert_eq!(on("1.10"), None);
        assert_eq!(on("draft"), None);
    }
}
