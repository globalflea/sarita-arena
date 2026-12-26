// Copyright (c) 2026 the Sarita project authors

//! One trace frame and its JSON Lines encoding.

use sarita_core::hashing::Adler32;

use crate::VirtualTime;
use crate::value::Value;

/// One recorded event: what happened, where, when, and with what payload text.
///
/// Times in traces are whole microseconds; `timestamp` is kept as virtual time (nanoseconds) and written in
/// microseconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Position in the trace, from 1.
    pub sequence_id: u64,
    /// When the frame was recorded.
    pub timestamp: VirtualTime,
    /// The node (or pseudo-node such as `Arena`, `Expect`, `Log`) the frame is about.
    pub source_node: String,
    /// What happened (`DELIVERED`, `SCENE_CHANGE`, a message type, …).
    pub event_type: String,
    /// The payload text.
    pub payload: String,
    /// Adler-32 of `sequence|micros|source|type|payload`, with `|sourceMicros` appended when `source_time` is set.
    pub checksum: u32,
    /// The time the frame's source gave for it, on the run's clock (a live run's adapter, corrected by the estimated
    /// clock offset); `None` for every frame not caused by such a source. Written as `sourceTime` only when set, so
    /// every other frame is written exactly as before (and as the Swift tool writes it).
    pub source_time: Option<VirtualTime>,
}

impl Frame {
    /// A frame with its checksum computed.
    pub fn new(
        sequence_id: u64,
        timestamp: VirtualTime,
        source_node: impl Into<String>,
        event_type: impl Into<String>,
        payload: impl Into<String>,
    ) -> Frame {
        let mut frame = Frame {
            sequence_id,
            timestamp,
            source_node: source_node.into(),
            event_type: event_type.into(),
            payload: payload.into(),
            checksum: 0,
            source_time: None,
        };
        frame.checksum = frame.expected_checksum();
        frame
    }

    /// The frame with its source's own time (`None`: none), the checksum computed again.
    pub fn with_source_time(mut self, source_time: Option<VirtualTime>) -> Frame {
        self.source_time = source_time;
        self.checksum = self.expected_checksum();
        self
    }

    /// Adds the member `bytes` to the payload of a `DELIVERED` frame and computes the checksum again: a live run knows
    /// the bytes of a message only once they have left, after its delivery was recorded. Other frames stay as they are.
    pub fn add_bytes(&mut self, bytes: &Value) {
        // A delivery's payload is an object with sorted members, all of which sort after `bytes`.
        let rest = self.payload.strip_prefix('{');
        // Those of the first writing stay (a mock's message to several connections is written on each).
        let rest = rest.filter(|rest| !rest.starts_with("\"bytes\":"));
        if let (Some(rest), "DELIVERED") = (rest, self.event_type.as_str()) {
            self.payload = format!("{{\"bytes\":{},{rest}", bytes.canonical_json());
            self.checksum = self.expected_checksum();
        }
    }

    fn expected_checksum(&self) -> u32 {
        let mut text = format!(
            "{}|{}|{}|{}|{}",
            self.sequence_id,
            self.timestamp.as_micros(),
            self.source_node,
            self.event_type,
            self.payload
        );
        if let Some(source_time) = self.source_time {
            text.push('|');
            text.push_str(&source_time.as_micros().to_string());
        }
        Adler32::checksum_str(&text)
    }

    /// Whether the checksum matches the frame's contents.
    pub fn is_valid_checksum(&self) -> bool {
        self.checksum == self.expected_checksum()
    }

    /// The frame's id, derived from its sequence number as Swift does: `00000000-0000-4000-8000-<12 hex digits>`
    /// (upper case, the low 48 bits of the sequence number), so identical runs give identical traces.
    pub fn id(&self) -> String {
        format!(
            "00000000-0000-4000-8000-{:012X}",
            self.sequence_id & 0xFFFF_FFFF_FFFF
        )
    }

    /// The frame as one JSON object with sorted keys, written as Swift's `JSONEncoder` writes a `TelemetryFrame`
    /// (`/` escaped as `\/`, other text verbatim). A source time is written as `"sourceTime":{"microseconds":N}`,
    /// in its sorted place; a frame without one is byte for byte Swift's.
    pub fn to_json_line(&self) -> String {
        let mut out = String::with_capacity(self.payload.len().saturating_add(160));
        out.push_str("{\"checksum\":");
        out.push_str(&self.checksum.to_string());
        out.push_str(",\"eventType\":");
        push_json_string(&mut out, &self.event_type);
        out.push_str(",\"id\":");
        push_json_string(&mut out, &self.id());
        out.push_str(",\"payload\":");
        push_json_string(&mut out, &self.payload);
        out.push_str(",\"sequenceID\":");
        out.push_str(&self.sequence_id.to_string());
        out.push_str(",\"sourceNode\":");
        push_json_string(&mut out, &self.source_node);
        if let Some(source_time) = self.source_time {
            out.push_str(",\"sourceTime\":{\"microseconds\":");
            out.push_str(&source_time.as_micros().to_string());
            out.push('}');
        }
        out.push_str(",\"timestamp\":{\"microseconds\":");
        out.push_str(&self.timestamp.as_micros().to_string());
        out.push_str("}}");
        out
    }
}

/// A JSON string literal as Foundation's `JSONEncoder` writes it.
fn push_json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_added_to_a_delivery_in_their_sorted_place_and_to_no_other_frame() {
        let bytes = Value::from("00ff");
        let of = |kind: &str| {
            let payload = r#"{"from":"A","payload":{"x":45.0},"type":"M"}"#;
            Frame::new(1, VirtualTime::ZERO, "B", kind, payload)
        };
        let mut delivery = of("DELIVERED");
        delivery.add_bytes(&bytes);
        let expected = r#"{"bytes":"00ff","from":"A","payload":{"x":45.0},"type":"M"}"#;
        assert_eq!(delivery.payload, expected);
        assert!(delivery.is_valid_checksum());
        // Written once more, on another connection.
        delivery.add_bytes(&Value::from("01"));
        assert_eq!(delivery.payload, expected);
        let mut other = of("M");
        other.add_bytes(&bytes);
        assert_eq!(other, of("M"));
    }
}
