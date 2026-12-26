// Copyright (c) 2026 the Sarita project authors
//
// The message catalogue: what under the root has one (`/catalogue/sources`), and the messages of an OpenAPI file or a
// described protocol with their fields (`/catalogue`), in one format.

import { type Fetch, getJson } from '../api';

/** A JSON value. */
export type JsonValue = string | number | boolean | null | JsonValue[] | { [key: string]: JsonValue };

/** A file that looks like OpenAPI (`supported`: 3.0 or 3.1). */
export interface OpenApiSource {
  kind: 'openapi';
  path: string;
  version: string;
  supported: boolean;
  size: number | null;
}

/** A protocol pack; one with problems has no catalogue. */
export interface ProtocolSource {
  kind: 'protocol';
  name: string;
  path: string;
  valid: boolean;
  problems: { message: string; location: string | null }[];
}

/** What `/catalogue/sources` answers. */
export interface CatalogueSources {
  sources: (OpenApiSource | ProtocolSource)[];
  truncated: boolean;
}

/** A value that a field may have. */
export interface FieldValue {
  value: JsonValue;
  /** Its number, in a described protocol. */
  code?: number;
  description?: string;
}

/** What a field is computed from (`of`, `algorithm`), or the `value` it always has: shown, not edited. */
export interface Derived {
  kind: 'count' | 'length' | 'checksum' | 'constant';
  of?: string;
  algorithm?: string;
  value?: JsonValue;
}

/** One form of a choice, and values of the deciding fields that select it. */
export interface Alternative {
  name: string;
  set: Record<string, JsonValue> | null;
  field: CatalogueField;
}

/** What decides the form of a field: the entry's message (`chosen`), or the user (`alternatives`). */
export type FieldChoice =
  | { on: string[]; chosen: string; others: string[] }
  | { on: string[]; chosen?: undefined; alternatives: Alternative[] };

/** A field, with the fields inside it. What does not apply is absent. */
export interface CatalogueField {
  /** Absent for the body itself and for the item of an array. */
  name?: string;
  in: 'path' | 'query' | 'header' | 'cookie' | 'body';
  /** Where it is inside its parameter or body: `lines[].count`; empty for the whole. */
  path: string;
  /** `string`, `integer`, `number`, `boolean`, `object`, `array`, `choice`; anything else only when `raw`. */
  type: string;
  required: boolean;
  /** To be edited as raw JSON, for the `reason`. */
  raw?: true;
  reason?: string;
  /** Cut because it holds itself. */
  recursive?: true;
  fields?: CatalogueField[];
  item?: CatalogueField;
  choice?: FieldChoice;
  title?: string;
  description?: string;
  format?: string;
  enum?: FieldValue[];
  /** Whether other numbers than those of `enum` can be sent. */
  enumOpen?: true;
  default?: JsonValue;
  example?: JsonValue;
  /** Of `default` and `example`: those too large to give. */
  omitted?: string[];
  minimum?: number;
  maximum?: number;
  exclusiveMinimum?: number;
  exclusiveMaximum?: number;
  multipleOf?: number;
  minLength?: number;
  maxLength?: number;
  byteLength?: number;
  pattern?: string;
  minItems?: number;
  maxItems?: number;
  itemsMultipleOf?: number;
  uniqueItems?: boolean;
  nullable?: true;
  readOnly?: true;
  writeOnly?: true;
  deprecated?: boolean;
  unit?: string;
  step?: number;
  derived?: Derived;
  /** Ties an answer to its request: a run gives it a value when it is left out. */
  pairs?: true;
  /** The part of an extension chain that it is in, from 1. */
  part?: number;
  style?: string;
  explode?: boolean;
  [detail: string]: unknown;
}

/** An operation of an OpenAPI file. */
export interface OperationEntry {
  kind: 'operation';
  id: string;
  method: string;
  path: string;
  tags: string[];
  summary?: string;
  description?: string;
  deprecated: boolean;
  /** JSON first; `form`: the body's fields are those of this type. */
  contentTypes?: { name: string; form: boolean }[];
  fields: CatalogueField[];
  answers: { status: string; description?: string; contentType?: string; body?: CatalogueField }[];
}

/** A message of a described protocol: `emit … "<name>" payload <body>`. */
export interface MessageEntry {
  kind: 'message';
  id: string;
  name: string;
  /** The type that is encoded, which holds the message. */
  messageType: string;
  direction: 'request' | 'answer' | 'message' | 'part';
  tags: string[];
  summary?: string;
  description?: string;
  fields: CatalogueField[];
  /** The entries of the messages that may answer it. */
  answers: { message: string; entry: string }[];
}

export type CatalogueEntry = OperationEntry | MessageEntry;

/** What `/catalogue` answers. */
export interface Catalogue {
  source: { kind: 'openapi' | 'protocol'; name: string };
  title: string;
  version: string | null;
  tags: { name: string; description?: string }[];
  entries: CatalogueEntry[];
  /** How many entries there are (that match the filter), those cut included. */
  total: number;
  truncated: boolean;
  problems: { message: string; at: string; line?: number; column?: number }[];
}

/** Whose catalogue is asked for. */
export type CatalogueOf = { path: string } | { protocol: string };

/** GET /api/v1/catalogue/sources. */
export function getCatalogueSources(fetchFn: Fetch = fetch): Promise<CatalogueSources> {
  return getJson<CatalogueSources>('/catalogue/sources', fetchFn);
}

/** GET /api/v1/catalogue; `filter` narrows it to the entries whose identifier, path, summary or tags hold the text. */
export function getCatalogue(of: CatalogueOf, filter = '', fetchFn: Fetch = fetch): Promise<Catalogue> {
  const query = new URLSearchParams({ ...of });
  if (filter !== '') query.set('filter', filter);
  return getJson<Catalogue>(`/catalogue?${query}`, fetchFn);
}

/** The body of an entry: the field sent as a whole, if it has one. */
export function bodyOf(entry: CatalogueEntry): CatalogueField | undefined {
  return entry.fields.find((field) => field.in === 'body');
}
