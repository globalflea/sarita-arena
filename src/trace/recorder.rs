// Copyright (c) 2026 the Sarita project authors

//! The recorder of one run's frames.

use super::Frame;
use crate::VirtualTime;
use crate::value::Value;

/// Numbers and keeps the frames of one run, in the order they were recorded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recorder {
    frames: Vec<Frame>,
}

impl Recorder {
    /// An empty recorder.
    pub fn new() -> Recorder {
        Recorder::default()
    }

    /// Records a frame and returns its sequence number (1 for the first frame).
    pub fn record(
        &mut self,
        time: VirtualTime,
        source: &str,
        event_type: &str,
        payload: impl Into<String>,
    ) -> u64 {
        self.record_stamped(time, None, source, event_type, payload)
    }

    /// Records a frame with its source's own time (`None`: as [`record`](Self::record)) and returns its sequence
    /// number.
    pub fn record_stamped(
        &mut self,
        time: VirtualTime,
        source_time: Option<VirtualTime>,
        source: &str,
        event_type: &str,
        payload: impl Into<String>,
    ) -> u64 {
        let sequence = self.next_sequence();
        let frame = Frame::new(sequence, time, source, event_type, payload);
        self.frames.push(frame.with_source_time(source_time));
        sequence
    }

    /// Adds the bytes that left for the message of delivery `sequence` ([`Frame::add_bytes`]); nothing without that
    /// frame.
    pub fn add_bytes(&mut self, sequence: u64, bytes: &Value) {
        let index = usize::try_from(sequence)
            .ok()
            .and_then(|n| n.checked_sub(1));
        if let Some(frame) = index.and_then(|index| self.frames.get_mut(index)) {
            frame.add_bytes(bytes);
        }
    }

    /// The sequence number the next frame will get.
    pub fn next_sequence(&self) -> u64 {
        u64::try_from(self.frames.len())
            .unwrap_or(u64::MAX)
            .saturating_add(1)
    }

    /// The frames so far.
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    /// The frames, giving up the recorder.
    pub fn into_frames(self) -> Vec<Frame> {
        self.frames
    }

    /// Every frame as JSON Lines, joined by newlines without a final newline (Swift's `exportJSONLines`).
    pub fn to_json_lines(&self) -> String {
        json_lines(&self.frames)
    }
}

/// `frames` as JSON Lines, joined by newlines without a final newline.
pub fn json_lines(frames: &[Frame]) -> String {
    frames
        .iter()
        .map(Frame::to_json_line)
        .collect::<Vec<_>>()
        .join("\n")
}
