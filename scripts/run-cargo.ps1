# Run cargo with the local toolchain and a space-free workspace drive if needed.
# Usage:  .\scripts\run-cargo.ps1 test --lib
#         .\scripts\run-cargo.ps1 check --all-targets
param(
  [Parameter(ValueFromRemainingArguments = $true)]
  [string[]]$CargoArgs
)
. (Join-Path $PSScriptRoot 'dev-env.ps1')
$ErrorActionPreference = 'Continue'

if (-not $CargoArgs -or $CargoArgs.Count -eq 0) {
  Write-Host 'Usage: .\scripts\run-cargo.ps1 <cargo subcommand> [args...]' -ForegroundColor Yellow
  exit 2
}

$hasManifest = $CargoArgs -contains '--manifest-path'
$manifest = Join-Path (Get-Location).Path 'src-tauri\Cargo.toml'
if ($hasManifest -or $CargoArgs[0] -match '^--(version|list|help)$') {
  & cargo @CargoArgs
} else {
  $first = $CargoArgs[0]
  $rest = @()
  if ($CargoArgs.Count -gt 1) { $rest = $CargoArgs[1..($CargoArgs.Count - 1)] }
  & cargo $first --manifest-path $manifest @rest
}
exit $LASTEXITCODE
