// Copyright (c) 2026 the Sarita project authors

//! Reading a trace written by `--trace` (JSON Lines of frames, as Swift's `JSONDecoder` reads a `TelemetryFrame`:
//! every field present and of its type; `sourceTime`, written only for frames caused by an adapter, is optional).

use serde_json::Value as Json;

use crate::VirtualTime;
use crate::trace::Frame;

/// The frames of a JSON Lines trace (empty lines skipped).
///
/// # Errors
/// A line that is not a frame: `line N: why`.
pub fn read_frames(text: &str) -> Result<Vec<Frame>, String> {
    let mut frames = Vec::new();
    for (index, line) in text.split('\n').enumerate() {
        if line.is_empty() {
            continue;
        }
        let number = index.saturating_add(1);
        let json: Json = serde_json::from_str(line).map_err(|e| format!("line {number}: {e}"))?;
        frames.push(frame(&json).map_err(|why| format!("line {number}: {why}"))?);
    }
    Ok(frames)
}

fn frame(json: &Json) -> Result<Frame, String> {
    let text = |key: &str| -> Result<String, String> {
        json.get(key)
            .and_then(Json::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("'{key}' is missing or not a string"))
    };
    let number = |value: Option<&Json>, key: &str| -> Result<u64, String> {
        value
            .and_then(Json::as_u64)
            .ok_or_else(|| format!("'{key}' is missing or not a whole number"))
    };
    text("id")?;
    let sequence = number(json.get("sequenceID"), "sequenceID")?;
    let checksum = u32::try_from(number(json.get("checksum"), "checksum")?)
        .map_err(|_| "'checksum' is out of range".to_owned())?;
    let micros = number(
        json.get("timestamp").and_then(|t| t.get("microseconds")),
        "timestamp.microseconds",
    )?;
    let timestamp = VirtualTime::from_ticks(
        micros
            .checked_mul(1_000)
            .ok_or("'timestamp' is out of range")?,
    );
    // Optional: the source's own time (frames caused by a live run's adapters); older traces have none.
    let source_time = match json.get("sourceTime") {
        None => None,
        Some(time) => {
            let micros = number(time.get("microseconds"), "sourceTime.microseconds")?;
            let ticks = micros
                .checked_mul(1_000)
                .ok_or("'sourceTime' is out of range")?;
            Some(VirtualTime::from_ticks(ticks))
        }
    };
    let mut frame = Frame::new(
        sequence,
        timestamp,
        text("sourceNode")?,
        text("eventType")?,
        text("payload")?,
    )
    .with_source_time(source_time);
    frame.checksum = checksum;
    Ok(frame)
}
