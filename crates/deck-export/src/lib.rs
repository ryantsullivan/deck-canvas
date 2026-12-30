//! Writes a laid-out deck to the files people take away. Every writer draws the same
//! [`deck_model::layout::Scene`], so what the canvas shows is what the file holds.
//!
//! The PowerPoint writer is our own: the slides, the theme and the charts are written as
//! OOXML parts, and each chart is a native chart with its data in an embedded workbook, so it
//! stays editable in PowerPoint.

pub mod chart;
mod chart_points;
mod chart_steps;
pub mod derived;
pub mod embed;
pub mod html;
mod labels;
pub mod media;
mod overlays;
pub mod pack_draft;
pub mod pdf;
mod places;
mod points;
pub mod pptx;
pub mod pptx_diagram;
mod pptx_flow;
mod pptx_layouts;
mod pptx_look;
mod pptx_parts;
pub mod pptx_template;
pub mod script;
pub mod svg;
mod svg_axes;
mod svg_bars;
pub mod svg_chart;
pub mod svg_diagram;
mod svg_pie;
mod svg_points;
pub mod xlsx;
pub mod xml;
pub mod zip;
