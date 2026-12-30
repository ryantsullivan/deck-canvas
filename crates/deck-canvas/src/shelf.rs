//! The packs in use while the engine runs. A pack that is added or changed in a folder of the
//! person's own is there the next time packs are asked for, so nobody restarts to try one.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use canvas_engine::Fonts;
use canvas_engine::kits::{Kit, PROJECT_CONFIG};

use crate::packs::{Packs, Places};

/// The files of the person's pack folders and of the kits the project makes, as they were when the packs were read.
pub(crate) type Stamp = Vec<(PathBuf, u64, Option<SystemTime>)>;

struct Now {
    packs: Arc<Packs>,
    fonts: Fonts,
    /// How many calls are at work with them.
    held: usize,
}

/// A call at work, which has the same packs and fonts from its start to its end.
pub struct Held<'a>(&'a Shelf);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.0.lock().expect("packs lock").held -= 1;
    }
}

pub struct Shelf(Mutex<Now>);

impl Shelf {
    pub fn new(packs: Packs) -> Shelf {
        Shelf(Mutex::new(Now { fonts: packs.fonts(), packs: Arc::new(packs), held: 0 }))
    }

    pub fn packs(&self) -> Arc<Packs> {
        self.0.lock().expect("packs lock").packs.clone()
    }

    /// The fonts of every pack, for pictures of slides and exports.
    pub fn fonts(&self) -> Fonts {
        self.0.lock().expect("packs lock").fonts.clone()
    }

    /// The packs as their folders are now, or as the calls at work have them.
    pub fn fresh(&self) -> Arc<Packs> {
        let mut now = self.0.lock().expect("packs lock");
        Shelf::renew(&mut now);
        now.packs.clone()
    }

    /// The same for a call, for as long as it keeps what it gets.
    pub fn hold(&self) -> Held<'_> {
        let mut now = self.0.lock().expect("packs lock");
        Shelf::renew(&mut now);
        now.held += 1;
        Held(self)
    }

    fn renew(now: &mut Now) {
        if now.held > 0 {
            return;
        }
        let places = &now.packs.places;
        if stamp(places) != now.packs.stamp || places.mended() {
            let packs = Packs::read(&now.packs.places);
            // Text in a font that is gone is drawn in another, so it is measured on that one too.
            for (family, weight, italic) in now.packs.faces().difference(&packs.faces()) {
                deck_model::fonts::remove(family, *weight, *italic);
            }
            *now = Now { fonts: packs.fonts(), packs: Arc::new(packs), held: 0 };
        }
    }
}

/// What a pack is read from, beside its `fonts/`.
const FILES: [&str; 7] = [
    "pack.json",
    "tokens.json",
    "tokens.css",
    "rules.json",
    "reviewer.md",
    "README.md",
    "template.pptx",
];

pub(crate) fn inside(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|e| e.path()).collect()
}

/// The files a pack in this folder is read from, whether they are there or not.
pub(crate) fn files_of(pack: &Path) -> Vec<PathBuf> {
    let files = FILES.iter().map(|name| pack.join(name));
    files.chain(inside(&pack.join("fonts"))).collect()
}

/// The files that a kit's pack is read from, whether they are there or not.
pub(crate) fn files_of_kit(kit: &Kit) -> Vec<PathBuf> {
    let named = kit.tokens.values().map(|file| kit.dir.join(file));
    let deck = kit.canvases.get("deck").map(|folder| files_of(&kit.dir.join(folder)));
    std::iter::once(kit.dir.join("kit.json"))
        .chain(named)
        .chain(inside(&kit.dir.join("fonts")))
        .chain(deck.into_iter().flatten())
        .collect()
}

/// What says whether a kit in this folder can be used, and which version it is: the folder is the
/// kit itself, or the plugin that holds it in `kit/`.
fn signs_of_kit(folder: &Path) -> Vec<PathBuf> {
    let plugin = ".claude-plugin/plugin.json";
    let beside = folder.parent().map(|parent| parent.join(plugin));
    let own = ["kit.json", "kit/kit.json", plugin].map(|file| folder.join(file));
    own.into_iter().chain(beside).collect()
}

/// The files that make the packs in the person's own folders, each of which is a pack or holds
/// some, and the project's kits.
pub(crate) fn stamp(places: &Places) -> Stamp {
    let packs = places.own.iter().flat_map(|own| std::iter::once(own.clone()).chain(inside(own)));
    let config = places.project.iter().map(|project| project.join(PROJECT_CONFIG));
    let dev = &places.kits.settings.dev;
    let signs = dev.iter().flat_map(|folder| signs_of_kit(folder));
    let made = places.kits.kits.iter().filter(|kit| dev.iter().any(|d| kit.dir.starts_with(d)));
    let mut out = Vec::new();
    for file in packs
        .flat_map(|pack| files_of(&pack))
        .chain(config)
        .chain(signs)
        .chain(made.flat_map(files_of_kit))
    {
        // Links are followed, as they are when a pack is read.
        if let Ok(meta) = std::fs::metadata(&file) {
            out.push((file, meta.len(), meta.modified().ok()));
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_is_there_as_soon_as_its_folder_is() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("packs");
        let shelf =
            Shelf::new(Packs::read(&Places { own: vec![own.clone()], ..Places::default() }));
        let first = shelf.fresh();
        assert!(!first.has("lark"));
        assert!(Arc::ptr_eq(&first, &shelf.fresh()), "nothing is read again without a change");
        std::fs::create_dir_all(own.join("lark")).unwrap();
        let write = |text: &str| std::fs::write(own.join("lark/pack.json"), text).unwrap();
        write(r#"{"deckPack":1,"name":"lark"}"#);
        assert!(
            !shelf.packs().has("lark") && shelf.fresh().has("lark") && shelf.packs().has("lark")
        );
        write(r#"{"deckPack":1,"name":"lark","version":"1.1.0"}"#);
        assert_eq!(shelf.fresh().named("lark").pack.version, "1.1.0");
        // A call at work keeps what it started with, whoever else asks.
        let version = || shelf.fresh().named("lark").pack.version.clone();
        let held = shelf.hold();
        write(r#"{"deckPack":1,"name":"lark","version":"1.20.0"}"#);
        assert_eq!(version(), "1.1.0");
        drop(held);
        assert_eq!(version(), "1.20.0");
    }

    #[test]
    fn a_page_reads_a_pack_again_only_when_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("lark")).unwrap();
        let write = |text: &str| std::fs::write(dir.path().join("lark/pack.json"), text).unwrap();
        write(r#"{"deckPack":1,"name":"lark"}"#);
        // Files that make no pack are not looked at.
        std::fs::write(dir.path().join("lark/notes.txt"), "one").unwrap();
        let shelf = Shelf::new(Packs::read(&Places {
            own: vec![dir.path().to_path_buf()],
            ..Places::default()
        }));
        let first = shelf.fresh();
        std::fs::write(dir.path().join("lark/notes.txt"), "one two").unwrap();
        assert!(Arc::ptr_eq(&first, &shelf.fresh()));
        let ask = |stamp: &str| {
            let q = [("name", "lark"), ("stamp", stamp)].map(|(k, v)| (k.into(), v.into()));
            shelf.fresh().answer(&q.into())
        };
        let had = ask("");
        assert_eq!(had["pack"]["name"], "lark");
        let stamp = had["stamp"].as_str().unwrap();
        assert_eq!(ask(stamp), serde_json::json!({ "stamp": stamp }));
        write(r#"{"deckPack":1,"name":"lark","label":"Larkspur"}"#);
        assert_eq!(ask(stamp)["pack"]["label"], "Larkspur");
    }
}
