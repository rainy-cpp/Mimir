import { fileURLToPath, URL } from 'node:url'
import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

const host = process.env.TAURI_DEV_HOST

// https://vite.dev/config/
export default defineConfig({
  plugins: [vue()],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: 'ws',
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ['**/src-tauri/**'],
    },
  },
  build: {
    target: 'es2021',
    // Terser is pinned as the production minifier for predictable output.
    // IMPORTANT: build the frontend from the REAL workspace path, not from the
    // subst drive used for windres (see scripts/tauri-build-frontend.mjs).
    // Building Vite under `X:\` produced a bundle that failed at runtime with
    // `Cannot read properties of undefined (reading '_s')`; both Oxc and Terser
    // are fine when built from the real path. The Tauri before* wrappers enforce
    // that automatically; never bypass them in tauri.conf.json.
    minify: 'terser',
    sourcemap: false,
  },
})
