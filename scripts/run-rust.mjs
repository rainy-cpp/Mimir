#!/usr/bin/env node
// Cross-platform wrapper used by npm scripts (test:rust).
// Windows: delegates to run-cargo.ps1, which loads the portable toolchain and
// maps the workspace to a drive letter if its path contains spaces.
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import path from 'node:path'

const scriptDir = path.dirname(fileURLToPath(import.meta.url))
const args = process.argv.slice(2)
let result
if (process.platform === 'win32') {
  // Use -Command instead of -File: Windows PowerShell's -File argument binding
  // rejects a literal `--` (needed for `cargo fmt -- --check`) and treats a
  // leading `--lib` as a script parameter. Quoting every argument through
  // -Command preserves array semantics for run-cargo.ps1.
  const quote = (value) => `'${String(value).replace(/'/g, "''")}'`
  const command = `& ${quote(path.join(scriptDir, 'run-cargo.ps1'))} ${args.map(quote).join(' ')}`
  result = spawnSync(
    'powershell.exe',
    ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', command],
    { stdio: 'inherit', cwd: process.cwd() },
  )
} else {
  result = spawnSync('cargo', args, { stdio: 'inherit', cwd: process.cwd() })
}
if (result.error) {
  console.error(`[run-rust] ${result.error.message}`)
  process.exit(1)
}
process.exit(result.status ?? 1)
