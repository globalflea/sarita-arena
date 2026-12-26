// Copyright (c) 2026 the Sarita project authors
//
// Vite: the development server (proxying /api to a running `sarita-arena-runner serve`), the static build into
// dist/ (embedded by the serve crate's build script), and vitest's component tests (jsdom).
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vitest/config';

// The runner the development server proxies to: serve's default address unless ARENA_SERVE_URL names another.
const runner = process.env.ARENA_SERVE_URL ?? 'http://127.0.0.1:7600';

export default defineConfig(({ mode }) => ({
  plugins: [svelte()],
  // Component tests mount Svelte's browser build in jsdom.
  resolve: mode === 'test' ? { conditions: ['browser'] } : undefined,
  server: {
    host: '127.0.0.1',
    port: 5173,
    strictPort: true,
    // changeOrigin: the runner checks the Host header, so the proxy sends the runner's own host.
    proxy: { '/api': { target: runner, changeOrigin: true } },
  },
  build: {
    outDir: 'dist',
    assetsDir: 'assets',
    emptyOutDir: true,
    // Everything as files under assets/ (no data: URLs), and no inline polyfill: the runner's Content-Security-Policy
    // allows only 'self'.
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    sourcemap: false,
  },
  test: {
    environment: 'jsdom',
    include: ['src/**/*.test.ts'],
  },
}));
