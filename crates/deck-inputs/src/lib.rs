//! Reads the files a deck is built from into plain rows and text. No I/O of its own: callers pass
//! a file's bytes, and every size inside them is checked before it is believed.

pub mod chart;
pub mod document;
pub mod format;
pub mod outline;
pub mod package;
pub mod sheet;
pub mod slides;
pub mod text;
pub mod workbook;
