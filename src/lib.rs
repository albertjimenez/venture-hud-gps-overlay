//! # dashcam-hud
//!
//! Library half of the `dashcam-hud` binary: telemetry extraction/parsing,
//! the HUD renderer, and the parallel render pipeline.
//!
//! The binary (`src/main.rs`) is a thin CLI on top of this crate; the split
//! keeps the renderer and pipeline usable from tests and examples
//! (see `examples/preview.rs`).

pub mod hud;
pub mod pipeline;
pub mod telemetry;
