#!/usr/bin/env node
// Tauri `beforeDevCommand`: always run the Vite dev server from the real
// project path (never from a subst drive), keeping module resolution identical
// to `npm run dev` in a normal terminal. See tauri-build-frontend.mjs.
import { spawnSync } from 'node:child_process'
import fs from 'node:fs'

let cwd = process.cwd()
try {
  cwd = fs.realpathSync.native(cwd)
} catch {
  // keep cwd
}
console.log(`[tauri-dev-frontend] npm run dev (cwd=${cwd})`)
const result = spawnSync(process.platform === 'win32' ? 'npm.cmd' : 'npm', ['run', 'dev'], {
  cwd,
  stdio: 'inherit',
  shell: process.platform === 'win32',
  env: process.env,
})
if (result.error) {
  console.error(`[tauri-dev-frontend] ${result.error.message}`)
  process.exit(1)
}
process.exit(result.status ?? 1)
