//! The deck module of the canvas engine: deck folders as live documents, Claude's tools for them,
//! and embeds of slides for other canvases.

pub mod activity;
mod arrange;
mod author;
pub mod blocks;
mod build;
pub mod converse;
pub mod data;
pub mod draw;
pub mod export;
mod files;
mod home;
pub mod hooks;
pub mod inputs;
mod listen;
pub mod live;
mod media;
pub mod module;
pub mod pack_tools;
pub mod packs;
pub(crate) mod page;
pub mod posted;
pub mod process;
mod raster;
pub mod review;
mod shelf;
pub mod store;
pub mod suggest;
pub mod tweak;
mod undo;
pub mod versions;

pub use module::DeckModule;
pub use packs::Packs;

/// A path as Claude and the files write it: with `/` between its folders, on Windows too.
pub(crate) fn slashed(path: &std::path::Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(windows) { path.replace('\\', "/") } else { path.into_owned() }
}

/// What Claude is told when it connects.
pub const INSTRUCTIONS: &str = "deck-canvas builds slide decks with the person in a live canvas. \
Each deck is a folder ending in `.deck`. Open or create the deck first and give the person the \
link. Read the outline with `read_deck`, and work one slide at a time. Use `look` to see a slide \
as the person sees it before you say it is done.";
