// Copyright (c) 2026 the Sarita project authors
import { createRawSnippet, flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import Panel from './Panel.svelte';

const body = createRawSnippet(() => ({ render: () => '<p class="content">Panel body</p>' }));

function show(id = 'p1', summary = '3 items'): { target: HTMLElement; instance: ReturnType<typeof mount> } {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const instance = mount(Panel, { target, props: { id, title: 'Items', summary, children: body } });
  flushSync();
  return { target, instance };
}

function chevron(target: HTMLElement): HTMLButtonElement {
  const button = target.querySelector('button');
  if (!button) throw new Error('no button');
  return button;
}

function bodyOf(target: HTMLElement): HTMLElement {
  const element = target.querySelector<HTMLElement>('.body');
  if (!element) throw new Error('no body');
  return element;
}

describe('the collapsible panel', () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => {
    document.body.innerHTML = '';
  });

  it('shows its title, summary and body, expanded at first', () => {
    const { target } = show();
    expect(target.querySelector('h2')?.textContent).toBe('Items');
    expect(target.querySelector('.summary')?.textContent).toBe('3 items');
    expect(target.querySelector('.content')?.textContent).toBe('Panel body');
    const button = chevron(target);
    expect(button.type).toBe('button');
    expect(button.getAttribute('aria-expanded')).toBe('true');
    expect(button.getAttribute('aria-controls')).toBe(bodyOf(target).id);
    expect(bodyOf(target).hidden).toBe(false);
  });

  it('collapses and expands with its chevron button, keeping the summary', () => {
    const { target } = show();
    chevron(target).click();
    flushSync();
    expect(chevron(target).getAttribute('aria-expanded')).toBe('false');
    expect(chevron(target).getAttribute('aria-label')).toBe('Expand Items');
    expect(bodyOf(target).hidden).toBe(true);
    expect(target.querySelector('.summary')?.textContent).toBe('3 items');
    chevron(target).click();
    flushSync();
    expect(chevron(target).getAttribute('aria-expanded')).toBe('true');
    expect(bodyOf(target).hidden).toBe(false);
  });

  it('remembers its collapsed state per panel id', () => {
    const first = show('remembered');
    chevron(first.target).click();
    flushSync();
    unmount(first.instance);
    const again = show('remembered');
    expect(chevron(again.target).getAttribute('aria-expanded')).toBe('false');
    expect(bodyOf(again.target).hidden).toBe(true);
    const other = show('another');
    expect(chevron(other.target).getAttribute('aria-expanded')).toBe('true');
    chevron(again.target).click();
    flushSync();
    unmount(again.instance);
    expect(chevron(show('remembered').target).getAttribute('aria-expanded')).toBe('true');
  });

  it('still works when storage refuses', () => {
    const original = Storage.prototype.getItem;
    const originalSet = Storage.prototype.setItem;
    Storage.prototype.getItem = () => {
      throw new Error('refused');
    };
    Storage.prototype.setItem = () => {
      throw new Error('refused');
    };
    try {
      const { target } = show('refused');
      expect(chevron(target).getAttribute('aria-expanded')).toBe('true');
      chevron(target).click();
      flushSync();
      expect(chevron(target).getAttribute('aria-expanded')).toBe('false');
    } finally {
      Storage.prototype.getItem = original;
      Storage.prototype.setItem = originalSet;
    }
  });
});
