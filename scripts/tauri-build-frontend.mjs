#!/usr/bin/env node
// Tauri `beforeBuildCommand`.
//
// On this workstation the Tauri CLI is run from a `subst` drive (X:) so GNU
// windres does not see spaces in the workspace path. However Vite 8 + Vue 3.5
// produce a broken production bundle when built with `cwd = X:\` (Pinia's
// injection breaks at runtime). Building the frontend from the real,
// non-substituted path avoids that while cargo still runs on X:\.
// `realpathSync.native` resolves the subst drive back to D:\Lestening Project.
import { spawnSync } from 'node:child_process'
import fs from 'node:fs'

let cwd = process.cwd()
try {
  cwd = fs.realpathSync.native(cwd)
} catch {
  // Keep the original cwd; non-Windows or unusual filesystems are unaffected.
}
console.log(`[tauri-build-frontend] npm run build (cwd=${cwd})`)
const result = spawnSync(process.platform === 'win32' ? 'npm.cmd' : 'npm', ['run', 'build'], {
  cwd,
  stdio: 'inherit',
  shell: process.platform === 'win32',
  env: process.env,
})
if (result.error) {
  console.error(`[tauri-build-frontend] ${result.error.message}`)
  process.exit(1)
}
process.exit(result.status ?? 1)
