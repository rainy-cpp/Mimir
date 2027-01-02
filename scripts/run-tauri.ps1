# Run the Tauri CLI with the local toolchain and a space-free workspace drive.
param(
  [Parameter(ValueFromRemainingArguments = $true)]
  [string[]]$TauriArgs
)
. (Join-Path $PSScriptRoot 'dev-env.ps1')
$ErrorActionPreference = 'Continue'
# `tauri dev/build` runs before*Command with this cwd (possibly X:\). The
# wrapper scripts resolve the subst drive back to the real path before Vite,
# because Vite 8 produces a broken bundle when invoked from X:\.

if (-not $TauriArgs -or $TauriArgs.Count -eq 0) {
  Write-Host 'Usage: .\scripts\run-tauri.ps1 <dev|build|icon|...> [args...]' -ForegroundColor Yellow
  exit 2
}

& npx --no-install tauri @TauriArgs
exit $LASTEXITCODE
