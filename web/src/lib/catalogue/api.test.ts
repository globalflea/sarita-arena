// Copyright (c) 2026 the Sarita project authors
import { describe, expect, it } from 'vitest';
import { ApiError, type Fetch } from '../api';
import { bodyOf, getCatalogue, getCatalogueSources } from './api';
import { DEVICE, SERVICE, SOURCES } from './recorded';

function answering(status: number, body: unknown): { fetch: Fetch; asked: string[] } {
  const asked: string[] = [];
  const fetch: Fetch = async (input) => {
    asked.push(input);
    return new Response(JSON.stringify(body), { status });
  };
  return { fetch, asked };
}

describe('the catalogue client', () => {
  it('lists the sources of both kinds', async () => {
    const { fetch, asked } = answering(200, SOURCES);
    const { sources, truncated } = await getCatalogueSources(fetch);
    expect(asked).toEqual(['/api/v1/catalogue/sources']);
    expect(truncated).toBe(false);
    const names = sources.map((source) => (source.kind === 'openapi' ? source.path : source.name));
    expect(names).toEqual(['service.yaml', 'modbus-tcp', 'report-stream']);
  });

  it('reads the operations of a file, with fields in the order of the file', async () => {
    const { fetch, asked } = answering(200, SERVICE);
    const catalogue = await getCatalogue({ path: 'api/a b.yaml' }, 'items & more', fetch);
    expect(asked).toEqual(['/api/v1/catalogue?path=api%2Fa+b.yaml&filter=items+%26+more']);
    const [entry] = catalogue.entries;
    if (entry?.kind !== 'operation') throw new Error('not an operation');
    expect([entry.id, entry.method, entry.path]).toEqual(['changeItem', 'PUT', '/items/{id}']);
    const body = bodyOf(entry);
    expect(body?.fields?.map((field) => field.name)).toEqual(['state', 'count', 'either']);
    expect(body?.fields?.[0]?.enum?.map((one) => one.value)).toEqual(['open', 'closed']);
    expect(body?.fields?.[2]).toMatchObject({ raw: true, reason: "a form cannot show 'oneOf'" });
    expect(entry.answers.map((answer) => answer.status)).toEqual(['200']);
  });

  it('reads the messages of a described protocol, with their choices', async () => {
    const { fetch, asked } = answering(200, DEVICE);
    const catalogue = await getCatalogue({ protocol: 'modbus-tcp' }, '', fetch);
    expect(asked).toEqual(['/api/v1/catalogue?protocol=modbus-tcp']);
    const write = catalogue.entries.find((entry) => entry.id === 'Request/WriteSingle');
    if (write?.kind !== 'message') throw new Error('not a message');
    expect([write.name, write.messageType, write.direction]).toEqual(['WriteSingle', 'Request', 'request']);
    const [header, , body] = bodyOf(write)?.fields ?? [];
    expect(body?.choice).toMatchObject({ on: ['function'], chosen: 'WriteSingle' });
    expect(header?.fields?.[2]?.derived).toEqual({ kind: 'length', of: 'rest' });
    // Every answer it names is an entry.
    const ids = catalogue.entries.map((entry) => entry.id);
    expect(write.answers.length).toBeGreaterThan(0);
    for (const answer of write.answers) expect(ids).toContain(answer.entry);
  });

  it('turns a refusal into an ApiError', async () => {
    const error = { kind: 'invalid', message: 'old.yaml is Swagger 2.0', location: null };
    const { fetch } = answering(422, { error });
    const failed = getCatalogue({ path: 'old.yaml' }, '', fetch);
    await expect(failed).rejects.toBeInstanceOf(ApiError);
    await expect(failed).rejects.toMatchObject({ kind: 'invalid', status: 422 });
  });
});
