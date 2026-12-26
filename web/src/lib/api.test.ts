// Copyright (c) 2026 the Sarita project authors
import { describe, expect, it } from 'vitest';
import { ApiError, type Fetch, getInfo, getJson, modeOf, type Info } from './api';

const INFO: Info = {
  name: 'sarita-arena-runner',
  version: '0.0.0-test',
  features: ['serve'],
  root: '/tmp/root',
  permissions: { live: false, edit: false },
  api: 'v1',
};

function answering(status: number, body: string, statusText = ''): { fetch: Fetch; asked: string[] } {
  const asked: string[] = [];
  const fetch: Fetch = async (input) => {
    asked.push(input);
    return new Response(body, { status, statusText, headers: { 'Content-Type': 'application/json' } });
  };
  return { fetch, asked };
}

async function failure(promise: Promise<unknown>): Promise<ApiError> {
  try {
    await promise;
  } catch (error) {
    expect(error).toBeInstanceOf(ApiError);
    return error as ApiError;
  }
  throw new Error('the call succeeded');
}

describe('the API client', () => {
  it('asks /api/v1/info and answers the info', async () => {
    const { fetch, asked } = answering(200, JSON.stringify(INFO));
    await expect(getInfo(fetch)).resolves.toEqual(INFO);
    expect(asked).toEqual(['/api/v1/info']);
  });

  it('turns the error shape into an ApiError with kind, message, location and status', async () => {
    const body = { error: { kind: 'invalid', message: 'line 2: not a frame', location: 't.jsonl:2:1' } };
    const { fetch } = answering(422, JSON.stringify(body));
    const error = await failure(getJson('/trace?path=t.jsonl', fetch));
    expect(error.kind).toBe('invalid');
    expect(error.message).toBe('line 2: not a frame');
    expect(error.location).toBe('t.jsonl:2:1');
    expect(error.status).toBe(422);
  });

  it('keeps a null location null', async () => {
    const { fetch } = answering(404, JSON.stringify({ error: { kind: 'not_found', message: 'no', location: null } }));
    const error = await failure(getInfo(fetch));
    expect(error.kind).toBe('not_found');
    expect(error.location).toBeNull();
  });

  it('reports an error answer without the error shape by its status', async () => {
    const { fetch } = answering(502, '<html>bad gateway</html>', 'Bad Gateway');
    const error = await failure(getInfo(fetch));
    expect(error.kind).toBe('http');
    expect(error.message).toBe('HTTP 502 Bad Gateway');
    expect(error.status).toBe(502);
  });

  it('reports a runner that does not answer as a network error', async () => {
    const fetch: Fetch = async () => {
      throw new TypeError('connection refused');
    };
    const error = await failure(getInfo(fetch));
    expect(error.kind).toBe('network');
    expect(error.status).toBe(0);
    expect(error.message).toContain('connection refused');
  });

  it('reports a success that is not JSON as an invalid answer', async () => {
    const { fetch } = answering(200, 'not json');
    expect((await failure(getInfo(fetch))).kind).toBe('invalid_response');
  });

  it('names the mode from the permissions', () => {
    expect(modeOf(INFO)).toBe('read-only');
    expect(modeOf({ ...INFO, permissions: { live: true, edit: true } })).toBe('allows live runs and editing');
  });
});
