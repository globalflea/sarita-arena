// Copyright (c) 2026 the Sarita project authors
//
// The typed client of the runner's HTTP interface (version 1, under /api/v1). Every failure becomes an ApiError with
// the interface's error shape: { error: { kind, message, location } }.

/** Where a filter expression went wrong (`error.position`, only for a bad filter expression). */
export interface FilterPosition {
  parameter: string;
  offset: number;
  line: number;
  column: number;
  expected: string | null;
}

/** The error shape the runner answers with. */
export interface ApiErrorBody {
  kind: string;
  message: string;
  location: string | null;
  position?: FilterPosition | null;
}

/** A failed call: the runner's error (kind, message, location, position) and the HTTP status (0 when no answer came). */
export class ApiError extends Error {
  readonly kind: string;
  readonly location: string | null;
  readonly position: FilterPosition | null;
  readonly status: number;

  constructor(body: ApiErrorBody, status: number) {
    super(body.message);
    this.name = 'ApiError';
    this.kind = body.kind;
    this.location = body.location;
    this.position = body.position ?? null;
    this.status = status;
  }
}

/** Any thrown value as an ApiError (kind `client` for one that is not). */
export function asApiError(cause: unknown): ApiError {
  return cause instanceof ApiError
    ? cause
    : new ApiError({ kind: 'client', message: cause instanceof Error ? cause.message : String(cause), location: null }, 0);
}

/** What GET /api/v1/info answers. */
export interface Info {
  name: string;
  version: string;
  features: string[];
  root: string;
  permissions: { live: boolean; edit: boolean };
  api: string;
}

/** The fetch function the client uses (replaced in tests). */
export type Fetch = (input: string, init?: RequestInit) => Promise<Response>;

const BASE = '/api/v1';

function isErrorBody(value: unknown): value is { error: ApiErrorBody } {
  if (typeof value !== 'object' || value === null || !('error' in value)) return false;
  const error = (value as { error: unknown }).error;
  return (
    typeof error === 'object' &&
    error !== null &&
    typeof (error as ApiErrorBody).kind === 'string' &&
    typeof (error as ApiErrorBody).message === 'string'
  );
}

/** GET of `path` (below /api/v1) answering JSON; throws ApiError on any failure. */
export async function getJson<T>(path: string, fetchFn: Fetch = fetch): Promise<T> {
  let response: Response;
  try {
    response = await fetchFn(BASE + path, { headers: { Accept: 'application/json' } });
  } catch (cause) {
    const message = cause instanceof Error ? cause.message : String(cause);
    throw new ApiError({ kind: 'network', message: `the runner did not answer: ${message}`, location: null }, 0);
  }
  let body: unknown;
  try {
    body = await response.json();
  } catch {
    body = undefined;
  }
  if (!response.ok) {
    if (isErrorBody(body)) {
      throw new ApiError({ ...body.error, location: body.error.location ?? null }, response.status);
    }
    throw new ApiError(
      { kind: 'http', message: `HTTP ${response.status} ${response.statusText}`.trim(), location: null },
      response.status,
    );
  }
  if (body === undefined) {
    throw new ApiError({ kind: 'invalid_response', message: 'the answer is not JSON', location: null }, response.status);
  }
  return body as T;
}

/** GET /api/v1/info. */
export function getInfo(fetchFn: Fetch = fetch): Promise<Info> {
  return getJson<Info>('/info', fetchFn);
}

/** The server's mode in a few words, from its permissions. */
export function modeOf(info: Info): string {
  const allowed = [info.permissions.live && 'live runs', info.permissions.edit && 'editing'].filter(Boolean);
  return allowed.length === 0 ? 'read-only' : `allows ${allowed.join(' and ')}`;
}
