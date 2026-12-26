// Copyright (c) 2026 the Sarita project authors

//! The trace of a run: frames with deterministic ids and an Adler-32 checksum, the recorder that numbers them,
//! and their JSON Lines form (field for field the Swift `TelemetryFrame` encoding, so traces of the two tools
//! can be diffed); frame classes for filtering (`class.rs`).

mod class;
mod frame;
mod recorder;

pub use class::{FRAME_TYPES, FrameClass, class_of};
pub use frame::Frame;
pub use recorder::{Recorder, json_lines};
