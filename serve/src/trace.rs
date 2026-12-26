// Copyright (c) 2026 the Sarita project authors

//! `/trace`: the frames of a trace file, paged and filtered, as they are in the file plus their number `n` and
//! `class` (and `hit` with `highlight=`); `/frame`: one of them. In a page, a `payload` over [`MAX_PAYLOAD`] bytes is
//! cut to a preview and the frame gains `truncated: true` and `payloadSize` (the whole payload's bytes); `/frame`
//! answers it whole. Filters always see the whole frame, never the preview. The file is read and checked with the tool's own frame reader on every
//! request, up to [`MAX_TRACE`] bytes (a later piece keeps an index of line offsets instead, so a page does not read
//! the whole file). `where=` keeps the frames its filter expression matches (AND with `source`, `type`, `text`);
//! `highlight=` marks the frames it matches among those kept, and the answer counts them and lists their numbers
//! (at most [`MAX_HIT_NUMBERS`]). `classCounts` counts the frames of every class over the whole trace, whatever the
//! filters.

use sarita_arena::contract::read_frames;
use sarita_arena::filter::Filter;
use sarita_arena::trace::{Frame, FrameClass, class_of};
use serde_json::{Value as Json, json};

use crate::error::{ApiError, ErrorKind};
use crate::files::read_text;
use crate::filter::param;
use crate::query::Query;
use crate::root::{Resolved, Root};

/// The largest trace file read (64 MiB).
pub(crate) const MAX_TRACE: u64 = 64 * 1024 * 1024;
/// Frames per page when `limit` is not given.
pub(crate) const DEFAULT_LIMIT: usize = 200;
/// The most frames per page (a larger `limit` is reduced to it).
pub(crate) const MAX_LIMIT: usize = 1000;
/// The most frame numbers in `hitNumbers` (`hitNumbersTruncated` says when there were more).
pub(crate) const MAX_HIT_NUMBERS: usize = 10_000;

/// The most bytes of a frame's `payload` in a page (16 KiB); a longer one is cut there, at a character boundary.
pub(crate) const MAX_PAYLOAD: usize = 16 * 1024;

/// What a `/trace` request asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TraceQuery {
    /// The trace file, relative to the root.
    pub(crate) path: String,
    /// How many matching frames to skip.
    pub(crate) offset: usize,
    /// How many matching frames to answer (1 to [`MAX_LIMIT`]).
    pub(crate) limit: usize,
    /// Only frames whose `sourceNode` is this.
    pub(crate) source: Option<String>,
    /// Only frames whose `eventType` is this.
    pub(crate) event_type: Option<String>,
    /// Only frames whose `payload` contains this text.
    pub(crate) text: Option<String>,
    /// Only frames this filter expression matches (`where`).
    pub(crate) filter: Option<Filter>,
    /// Frames to mark as hits (`highlight`).
    pub(crate) highlight: Option<Filter>,
}

impl TraceQuery {
    /// From a request's query (`path`, `offset`, `limit`, `source`, `type`, `text`, `where`, `highlight`; empty
    /// filters are none).
    ///
    /// # Errors
    /// `bad_request` for a missing path, a number that is not one, `limit=0` or a bad filter expression.
    pub(crate) fn from_query(query: &Query) -> Result<TraceQuery, ApiError> {
        let limit = query.number("limit", DEFAULT_LIMIT)?;
        if limit == 0 {
            return Err(ApiError::new(
                ErrorKind::BadRequest,
                "the parameter 'limit' must be at least 1",
            ));
        }
        Ok(TraceQuery {
            path: query.required("path")?.to_owned(),
            offset: query.number("offset", 0)?,
            limit: limit.min(MAX_LIMIT),
            source: query.non_empty("source"),
            event_type: query.non_empty("type"),
            text: query.non_empty("text"),
            filter: param(query, "where")?,
            highlight: param(query, "highlight")?,
        })
    }
}

/// `{ path, total, matched, offset, classCounts, frames }`, and with `highlight` also `hits`, `hitNumbers` and
/// `hitNumbersTruncated`.
///
/// # Errors
/// The path's and [`read_text`]'s refusals; `invalid` with the line's location when a line is not a frame.
pub(crate) fn page(root: &Root, request: &TraceQuery) -> Result<Json, ApiError> {
    let found = root.resolve(&request.path)?;
    let (text, frames) = read(&found)?;
    let matching: Vec<(&Frame, &str)> = frames
        .iter()
        .zip(lines(&text))
        .filter(|(frame, _)| kept(request, frame))
        .collect();
    let hit = |frame: &Frame| request.highlight.as_ref().is_some_and(|h| h.matches(frame));
    let window = matching
        .iter()
        .skip(request.offset)
        .take(request.limit)
        .map(|(frame, line)| {
            let mut value = numbered(&found, frame, line)?;
            if let Some(object) = value.as_object_mut() {
                shorten(object, &frame.payload);
                if request.highlight.is_some() {
                    object.insert("hit".into(), json!(hit(frame)));
                }
            }
            Ok(value)
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    let mut answer = json!({
        "path": found.relative,
        "total": frames.len(),
        "matched": matching.len(),
        "offset": request.offset,
        "classCounts": class_counts(&frames),
        "frames": window,
    });
    if let (Some(_), Some(object)) = (&request.highlight, answer.as_object_mut()) {
        let hits: Vec<u64> = matching
            .iter()
            .filter(|(frame, _)| hit(frame))
            .map(|(frame, _)| frame.sequence_id)
            .collect();
        object.insert("hits".into(), json!(hits.len()));
        object.insert(
            "hitNumbersTruncated".into(),
            json!(hits.len() > MAX_HIT_NUMBERS),
        );
        object.insert(
            "hitNumbers".into(),
            json!(hits.get(..MAX_HIT_NUMBERS).unwrap_or(&hits)),
        );
    }
    Ok(answer)
}

/// `/frame?path=<trace>&n=<number>`: `{ path, frame }`, the frame as a page has it but with its whole payload.
///
/// # Errors
/// As [`page`]; `bad_request` for a missing or bad `n`; `not_found` when no frame has that number.
pub(crate) fn one(root: &Root, query: &Query) -> Result<Json, ApiError> {
    let path = query.required("path")?;
    query.required("n")?;
    let n = query.number("n", 0)?;
    let found = root.resolve(path)?;
    let (text, frames) = read(&found)?;
    let (frame, line) = frames
        .iter()
        .zip(lines(&text))
        .find(|(frame, _)| usize::try_from(frame.sequence_id) == Ok(n))
        .ok_or_else(|| {
            ApiError::new(
                ErrorKind::NotFound,
                format!("'{}' has no frame {n}", found.relative),
            )
        })?;
    Ok(json!({ "path": found.relative, "frame": numbered(&found, frame, line)? }))
}

/// A trace file's text and its frames, one for each of its [`lines`].
fn read(found: &Resolved) -> Result<(String, Vec<Frame>), ApiError> {
    let (text, _) = read_text(found, MAX_TRACE)?;
    let frames = read_frames(&text).map_err(|why| {
        let error = ApiError::new(ErrorKind::Invalid, format!("'{}': {why}", found.relative));
        match line_of(&why) {
            Some(line) => error.at(format!("{}:{line}:1", found.relative)),
            None => error,
        }
    })?;
    Ok((text, frames))
}

/// The lines that hold frames: `read_frames` skips empty lines; the same lines here, in the same order.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n').filter(|line| !line.is_empty())
}

/// The frame's line as JSON, with its number `n` and its `class`.
fn numbered(found: &Resolved, frame: &Frame, line: &str) -> Result<Json, ApiError> {
    let mut value: Json = serde_json::from_str(line)
        .map_err(|e| ApiError::new(ErrorKind::Invalid, format!("'{}': {e}", found.relative)))?;
    if let Some(object) = value.as_object_mut() {
        object.insert("n".into(), json!(frame.sequence_id));
        object.insert("class".into(), json!(class_of(&frame.event_type).as_str()));
    }
    Ok(value)
}

/// Cuts a payload over [`MAX_PAYLOAD`] to a preview and says so (`truncated`, `payloadSize`).
fn shorten(object: &mut serde_json::Map<String, Json>, payload: &str) {
    if payload.len() <= MAX_PAYLOAD {
        return;
    }
    let preview = payload
        .get(..payload.floor_char_boundary(MAX_PAYLOAD))
        .unwrap_or_default();
    object.insert("payload".into(), json!(preview));
    object.insert("truncated".into(), json!(true));
    object.insert("payloadSize".into(), json!(payload.len()));
}

/// `{ class: count }` over `frames`, every class present (0 when none).
fn class_counts(frames: &[Frame]) -> Json {
    let mut counts = serde_json::Map::new();
    for class in FrameClass::ALL {
        counts.insert(class.as_str().into(), json!(0));
    }
    for frame in frames {
        if let Some(count) = counts.get_mut(class_of(&frame.event_type).as_str()) {
            *count = json!(count.as_u64().unwrap_or(0).saturating_add(1));
        }
    }
    Json::Object(counts)
}

/// Whether the frame passes every filter of the request.
fn kept(request: &TraceQuery, frame: &Frame) -> bool {
    request
        .source
        .as_ref()
        .is_none_or(|s| &frame.source_node == s)
        && request
            .event_type
            .as_ref()
            .is_none_or(|t| &frame.event_type == t)
        && request
            .text
            .as_ref()
            .is_none_or(|t| frame.payload.contains(t.as_str()))
        && request.filter.as_ref().is_none_or(|f| f.matches(frame))
}

/// The line number of a frame reader's error (`line N: why`).
fn line_of(why: &str) -> Option<usize> {
    why.strip_prefix("line ")?.split(':').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_have_defaults_and_bounds() {
        let parsed = TraceQuery::from_query(
            &Query::parse(Some("path=t.jsonl&limit=5000&type=&source=Device1")).unwrap(),
        )
        .unwrap();
        assert_eq!(parsed.limit, MAX_LIMIT);
        assert_eq!(parsed.offset, 0);
        assert_eq!(parsed.event_type, None);
        assert_eq!(parsed.source.as_deref(), Some("Device1"));
        assert_eq!(
            TraceQuery::from_query(&Query::parse(Some("path=t.jsonl")).unwrap())
                .unwrap()
                .limit,
            DEFAULT_LIMIT
        );
        for bad in [
            "limit=1",
            "path=t.jsonl&limit=0",
            "path=t.jsonl&offset=x",
            "path=t.jsonl&where=n%3D",
            "path=t.jsonl&highlight=(",
        ] {
            let error = TraceQuery::from_query(&Query::parse(Some(bad)).unwrap()).unwrap_err();
            assert_eq!(error.kind, ErrorKind::BadRequest, "{bad}");
        }
        assert_eq!(line_of("line 12: 'id' is missing"), Some(12));
        assert_eq!(line_of("other"), None);
    }
}
