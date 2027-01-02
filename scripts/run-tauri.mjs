#!/usr/bin/env node
// Cross-platform wrapper for `npm run tauri:dev` / `tauri:build`.
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import path from 'node:path'

const scriptDir = path.dirname(fileURLToPath(import.meta.url))
const args = process.argv.slice(2)
let result
if (process.platform === 'win32') {
  result = spawnSync(
    'powershell.exe',
    [
      '-NoProfile',
      '-ExecutionPolicy',
      'Bypass',
      '-File',
      path.join(scriptDir, 'run-tauri.ps1'),
      ...args,
    ],
    { stdio: 'inherit', cwd: process.cwd() },
  )
} else {
  result = spawnSync('npx', ['--no-install', 'tauri', ...args], {
    stdio: 'inherit',
    cwd: process.cwd(),
  })
}
if (result.error) {
  console.error(`[run-tauri] ${result.error.message}`)
  process.exit(1)
}
process.exit(result.status ?? 1)
