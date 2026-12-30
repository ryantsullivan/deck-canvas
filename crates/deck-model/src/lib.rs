//! The deck-canvas slide model: the files of a deck folder as Rust types, and the light text
//! markup. No I/O and no async, so the same code runs in the engine and, as WebAssembly, in the
//! canvas.

mod arial;
// What the AI is called, from the shared engine. This crate also builds for the page, which the engine
// does not, so it takes the file and not the crate.
#[path = "../../../vendor/canvas-design/engine/crates/canvas-engine/src/ai.rs"]
pub mod ai;
pub mod check;
pub mod comments;
pub mod connector;
pub mod csv;
pub mod design;
pub mod diagram;
pub mod facts;
pub mod fit;
pub mod fonts;
pub mod grid;
pub mod icons;
pub mod layout;
pub mod markup;
pub mod model;
pub mod numbers;
pub mod overlay;
pub mod pack;
pub mod picture;
pub mod refit;
pub mod relayout;
pub mod rules;
pub mod space;
pub mod suggestions;
pub mod table;
pub mod tweaks;
pub mod versions;
pub mod web;

pub use model::*;
