// Copyright (c) 2026 the Sarita project authors
import { describe, expect, it } from 'vitest';
import { type TraceState, defaultState, fromQuery, toQuery } from './state';

describe('the trace screen in the page address', () => {
  it('round-trips every part of the state', () => {
    const state: TraceState = {
      path: 'runs/a b/trace.jsonl',
      filter: 'source = "Device 1" and payload.path =~ /^\\/task/',
      mode: 'hide',
      search: 'x&y=z#?',
      regex: true,
      off: ['faults', 'internal'],
      frame: 42,
    };
    expect(fromQuery(toQuery(state))).toEqual(state);
  });

  it('writes nothing for the defaults and reads defaults from nothing', () => {
    expect(toQuery(defaultState())).toBe('');
    expect(fromQuery('')).toEqual(defaultState());
    expect(defaultState().off).toEqual(['internal']);
  });

  it('keeps "every class on" apart from the default', () => {
    const all = { ...defaultState(), path: 't.jsonl', off: [] };
    expect(toQuery(all)).toBe('?path=t.jsonl&off=');
    expect(fromQuery(toQuery(all)).off).toEqual([]);
  });

  it('ignores what it does not know', () => {
    const state = fromQuery('?mode=other&regex=yes&off=nope,rules&frame=-3');
    expect(state.mode).toBe('highlight');
    expect(state.regex).toBe(false);
    expect(state.off).toEqual(['rules']);
    expect(state.frame).toBeNull();
    expect(fromQuery('?frame=abc').frame).toBeNull();
  });
});
