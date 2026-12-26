// Copyright (c) 2026 the Sarita project authors

//! A recorded trace as invariants see it: each frame with the values an expression can read at it.

use crate::trace::Frame;
use crate::value::{Object, Value};

use super::invariants::event_contents;

/// The frames of a run, and for each frame the evaluation context of invariant expressions: `Shared` as it was
/// when the frame was recorded, `Arena.Time` (the frame's time in microseconds), and `Event` (`Type`, `Source`,
/// `Payload`, and the parsed contents `Data` and `Delivery`).
#[derive(Debug, Clone, Default)]
pub struct TraceView {
    frames: Vec<Frame>,
    contexts: Vec<Object>,
}

impl TraceView {
    /// The frames alone, for predicates that read frames directly.
    pub fn new(frames: Vec<Frame>) -> TraceView {
        TraceView {
            frames,
            contexts: Vec::new(),
        }
    }

    /// The frames with their evaluation contexts. `shared` lists `Shared` (the object `{"Shared": …}`) after each
    /// change, keyed by the sequence number of the first frame recorded after it.
    pub fn with_contexts(frames: Vec<Frame>, shared: &[(u64, Object)]) -> TraceView {
        let empty: Object = [("Shared".to_owned(), Value::Object(Object::new()))].into();
        let mut contexts = Vec::with_capacity(frames.len());
        let mut current = &empty;
        let mut next = 0;
        for frame in &frames {
            while let Some((sequence, snapshot)) = shared.get(next) {
                if *sequence > frame.sequence_id {
                    break;
                }
                current = snapshot;
                next += 1;
            }
            let mut context = current.clone();
            let micros = i64::try_from(frame.timestamp.as_micros()).unwrap_or(i64::MAX);
            context.insert(
                "Arena".into(),
                Value::Object([("Time".to_owned(), Value::Integer(micros))].into()),
            );
            let (data, delivery) = event_contents(frame);
            let event: Object = [
                ("Type".to_owned(), Value::String(frame.event_type.clone())),
                (
                    "Source".to_owned(),
                    Value::String(frame.source_node.clone()),
                ),
                ("Payload".to_owned(), Value::String(frame.payload.clone())),
                ("Data".to_owned(), data),
                ("Delivery".to_owned(), delivery),
            ]
            .into();
            context.insert("Event".into(), Value::Object(event));
            contexts.push(context);
        }
        TraceView { frames, contexts }
    }

    /// The frames.
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    /// The frames, giving up the view.
    pub fn into_frames(self) -> Vec<Frame> {
        self.frames
    }

    /// The frame at `index` and its context (empty when the view has none).
    pub(super) fn at(&self, index: usize) -> Option<(&Frame, &Object)> {
        static EMPTY: Object = Object::new();
        let frame = self.frames.get(index)?;
        Some((frame, self.contexts.get(index).unwrap_or(&EMPTY)))
    }
}
