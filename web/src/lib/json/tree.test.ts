// Copyright (c) 2026 the Sarita project authors
import { describe, expect, it } from 'vitest';
import * as model from './tree';

const VALUE = { id: 7, items: [{ name: 'Line', tags: ['a', 'b'] }, { name: 'Panel', tags: [] }], held: '{"deep":{"x":[1]}}' };
const keys = (value: unknown, state: model.TreeState): string[] =>
  model.visibleRows(value, state).map((r) => model.pathText(r.path) + (r.kind === 'more' ? '+more' : ''));
const find = (value: unknown, state: model.TreeState, text: string): model.Match[] => {
  const matcher = model.matcher(text, false);
  return matcher && 'test' in matcher ? model.findMatches(value, state.parsed, matcher.test) : [];
};

describe('the JSON tree model', () => {
  it('opens two levels at first, with counts on the closed branches', () => {
    const rows = model.visibleRows(VALUE, model.newTree());
    expect(keys(VALUE, model.newTree())).toEqual(['', 'id', 'items', 'items[0]', 'items[1]', 'held']);
    expect(rows.map((r) => r.open)).toEqual([true, false, true, false, false, false]);
    expect(rows[3]).toMatchObject({ kind: 'object', count: 2, depth: 2, name: 0, position: 1, siblings: 2 });
  });

  it('expands and collapses everything, and single branches after that', () => {
    const all = model.expandAll(model.newTree());
    expect(keys(VALUE, all)).toEqual([
      ...['', 'id', 'items', 'items[0]', 'items[0].name', 'items[0].tags', 'items[0].tags[0]', 'items[0].tags[1]'],
      ...['items[1]', 'items[1].name', 'items[1].tags', 'held'],
    ]);
    const none = model.collapseAll(all);
    expect(keys(VALUE, none)).toEqual(['', 'id', 'items', 'held']);
    expect(keys(VALUE, model.setOpen(none, model.keyOf(['items']), true))).toContain('items[1]');
    expect(keys(VALUE, model.setOpen(none, model.keyOf([]), false))).toEqual(['']);
  });

  it('shows a string as the JSON it holds, in place, and back', () => {
    const parsed = model.parseInPlace(model.newTree(), ['held'], VALUE.held);
    const rows = model.visibleRows(VALUE, model.expandAll(parsed));
    const held = rows.find((r) => r.name === 'held');
    expect(held).toMatchObject({ parsed: true, kind: 'object', count: 1, heldIn: null, value: VALUE.held });
    expect(rows.find((r) => r.name === 'x')).toMatchObject({ path: ['held', 'deep', 'x'], heldIn: 1 });
    expect(keys(VALUE, parsed)).toContain('held.deep');
    expect(keys(VALUE, model.showAsString(parsed, ['held']))).toEqual(keys(VALUE, model.newTree()));
    const same = model.newTree();
    for (const text of ['plain', '42', '{broken}', '"{}"']) expect(model.parseInPlace(same, ['held'], text)).toBe(same);
  });

  it('finds names and values in closed branches and opens the way to them', () => {
    const start = model.collapseAll(model.newTree());
    const matches = find(VALUE, start, 'PANEL');
    expect(matches).toMatchObject([{ path: ['items', 1, 'name'], inName: false, inValue: true }]);
    expect(keys(VALUE, model.openMatches(start, matches))).toContain('items[1].name');
    expect(keys(VALUE, model.openMatches(start, matches))).not.toContain('items[0].name');
    expect(find(VALUE, start, 'tags').map((m) => m.inName)).toEqual([true, true]);
    // Array indexes are not names; JSON held in a string is searched as a tree once it is shown as one.
    expect(find(VALUE, start, '1').map((m) => model.pathText(m.path))).toEqual(['held']);
    const parsed = model.parseInPlace(start, ['held'], VALUE.held);
    expect(find(VALUE, parsed, '1').map((m) => model.pathText(m.path))).toEqual(['held.deep.x[0]']);
  });

  it('takes a regular expression and reports a bad one', () => {
    const good = model.matcher('^p.*l$', true);
    expect(good && 'test' in good && good.test('Panel')).toBe(true);
    expect(model.matcher('(', true)).toHaveProperty('error');
    expect(model.matcher('', true)).toBeNull();
  });

  it('caps the children of one node and shows more on request or for a match', () => {
    const list = Array.from({ length: 450 }, (_, i) => `item ${i}`);
    const start = model.newTree();
    const rows = model.visibleRows(list, start);
    expect(rows.length).toBe(1 + model.CHILD_CAP + 1);
    expect(rows[rows.length - 1]).toMatchObject({ kind: 'more', count: 250, path: [] });
    const more = model.visibleRows(list, model.showMore(start, []));
    expect(more[more.length - 1]).toMatchObject({ kind: 'more', count: 50 });
    expect(model.visibleRows(list, model.showMore(model.showMore(start, []), [])).length).toBe(451);
    const [match] = find(list, start, 'item 449');
    expect(keys(list, model.reveal(list, start, match))).toContain('[449]');
  });
});
