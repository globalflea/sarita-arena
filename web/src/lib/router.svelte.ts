// Copyright (c) 2026 the Sarita project authors
//
// A small client-side router on the History API: the address path is the page. The runner answers index.html for any
// path outside /api, so every page can be linked and reloaded.

/** The top navigation, in order. The overview (`/`) and Trace are built; the others say so. */
export const NAV = [
  { path: '/run', label: 'Run' },
  { path: '/trace', label: 'Trace' },
  { path: '/suites', label: 'Suites' },
  { path: '/explore', label: 'Explore' },
] as const;

let current = $state(typeof location === 'undefined' ? '/' : location.pathname);

if (typeof window !== 'undefined') {
  window.addEventListener('popstate', () => {
    current = location.pathname;
  });
}

/** The current path, and navigation without a page load. */
export const router = {
  get path(): string {
    return current;
  },
  go(path: string): void {
    if (path === current) return;
    history.pushState(null, '', path);
    current = path;
  },
};

/** A link's click: handled by the router unless the user asked for a new tab or window. */
export function navigate(event: MouseEvent, path: string): void {
  if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
    return;
  }
  event.preventDefault();
  router.go(path);
}
