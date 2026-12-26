// Copyright (c) 2026 the Sarita project authors
//
// The calls of the trace screen: folders (`/files`), pages of frames (`/trace`), one whole frame (`/frame`) and checking a filter expression
// (`/filter`).

import { type ApiError, type Fetch, asApiError, getJson } from '../api';

/** One entry of a folder. */
export interface FileEntry {
  name: string;
  path: string;
  kind: string;
  size: number | null;
  modified: number | null;
}

/** What `/files` answers. */
export interface Folder {
  dir: string;
  entries: FileEntry[];
  truncated: boolean;
}

/** One frame as `/trace` answers it: the file's fields plus `n`, `class` and (with a highlight) `hit`. */
export interface TraceFrame {
  n: number;
  class: string;
  hit?: boolean;
  sequenceID: number;
  sourceNode: string;
  eventType: string;
  /** The whole payload, or its first part when `truncated` is true. */
  payload: string;
  truncated?: boolean;
  /** The whole payload's size in bytes (only with `truncated`). */
  payloadSize?: number;
  timestamp?: { microseconds?: number } | null;
  [field: string]: unknown;
}

/** What `/trace` answers. */
export interface TracePage {
  path: string;
  total: number;
  matched: number;
  offset: number;
  classCounts: Record<string, number>;
  frames: TraceFrame[];
  hits?: number;
  hitNumbers?: number[];
  hitNumbersTruncated?: boolean;
}

/** What a page request asks for. */
export interface TraceRequest {
  path: string;
  offset: number;
  limit: number;
  where: string;
  highlight: string;
}

/** What `/filter` answers. */
export interface FilterCheck {
  normalized: string;
  ast: unknown;
}

/** The query string of a page request (empty filters left out). */
export function traceQuery(request: TraceRequest): string {
  const params = new URLSearchParams({
    path: request.path,
    offset: String(request.offset),
    limit: String(request.limit),
  });
  if (request.where) params.set('where', request.where);
  if (request.highlight) params.set('highlight', request.highlight);
  return params.toString();
}

/** GET /api/v1/files. */
export function getFolder(dir: string, fetchFn: Fetch = fetch): Promise<Folder> {
  return getJson<Folder>(`/files?${new URLSearchParams({ dir })}`, fetchFn);
}

/** GET /api/v1/trace. */
export function getTrace(request: TraceRequest, fetchFn: Fetch = fetch): Promise<TracePage> {
  return getJson<TracePage>(`/trace?${traceQuery(request)}`, fetchFn);
}

/** GET /api/v1/frame: one frame with its whole payload. */
export async function getFrame(path: string, n: number, fetchFn: Fetch = fetch): Promise<TraceFrame> {
  const query = new URLSearchParams({ path, n: String(n) });
  return (await getJson<{ path: string; frame: TraceFrame }>(`/frame?${query}`, fetchFn)).frame;
}

/** GET /api/v1/filter. */
export function checkFilter(expression: string, fetchFn: Fetch = fetch): Promise<FilterCheck> {
  return getJson<FilterCheck>(`/filter?${new URLSearchParams({ where: expression })}`, fetchFn);
}

/** What the runner finds wrong with `expression`; null when it is fine (or empty). */
export async function filterProblem(expression: string, fetchFn: Fetch = fetch): Promise<ApiError | null> {
  if (expression.trim() === '') return null;
  try {
    await checkFilter(expression, fetchFn);
    return null;
  } catch (cause) {
    return asApiError(cause);
  }
}

/** A frame's run time in seconds, as text (6 decimals), or '' without one. */
export function timeText(frame: TraceFrame): string {
  const us = frame.timestamp?.microseconds;
  return typeof us === 'number' ? (us / 1e6).toFixed(6) : '';
}

/** The payload on one line: white space runs folded to one space. */
export function preview(payload: string): string {
  return payload.replace(/\s+/g, ' ').trim();
}
