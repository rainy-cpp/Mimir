# Local toolchain bootstrap for this Windows workstation (portable Rust GNU + w64devkit).
# Usage:  . .\scripts\dev-env.ps1
# Note:   GNU windres (used by tauri-build) cannot handle a workspace path that
#         contains spaces. When needed we create a temporary drive mapping with
#         `subst` and change the current PowerShell location to that drive. The
#         files are the same; commands like `cargo test` and `npm run tauri:dev`
#         then work directly. Mapping disappears after a reboot; re-run this
#         script (or use the VS Code tasks) in a new terminal.
# NOTE: never set $ErrorActionPreference = 'Stop' here. PowerShell 5.1 turns
# native tools' stderr progress output (cargo, tauri, npx) into terminating
# errors when the preference is Stop, even though the command is succeeding.
$ErrorActionPreference = 'Continue'
$toolRoot = 'D:\Tools\ielts-toolchain'

$mappings = @{}
foreach ($line in (subst 2>$null)) {
  if ($line -match '^([A-Za-z]):\\?:\s*=>\s*(.+?)\s*$') {
    $mappings[$Matches[1].ToUpper()] = $Matches[2]
  }
}
$workspace = (Get-Location).Path
$rootDrive = [System.IO.Path]::GetPathRoot($workspace).TrimEnd('\').TrimEnd(':').ToUpper()
if ($mappings.ContainsKey($rootDrive)) { $realWorkspace = $mappings[$rootDrive] } else { $realWorkspace = $workspace }

if ($realWorkspace -match '\s') {
  $existing = @($mappings.GetEnumerator() | Where-Object { $_.Value.TrimEnd('\') -ieq $realWorkspace.TrimEnd('\') } | Select-Object -First 1)
  if ($existing.Count -gt 0) {
    $driveLetter = $existing[0].Key
  } else {
    $used = @($mappings.Keys) + @(Get-PSDrive -PSProvider FileSystem | ForEach-Object { $_.Name })
    $driveLetter = @('X', 'Y', 'Z', 'W', 'V', 'U', 'T', 'S', 'R', 'Q', 'P', 'O', 'N', 'M') | Where-Object { $_ -notin $used } | Select-Object -First 1
    if ($driveLetter) {
      subst "${driveLetter}:" $realWorkspace | Out-Null
      if ($LASTEXITCODE -eq 0) {
        Write-Host "Mapped workspace ${driveLetter}:\ -> $realWorkspace (for GNU windres compatibility)." -ForegroundColor DarkGray
      } else {
        $driveLetter = $null
      }
    }
  }
  if ($driveLetter) { Set-Location "${driveLetter}:\" }
}

if (Test-Path (Join-Path $toolRoot 'cargo\bin\cargo.exe')) {
  $env:CARGO_HOME = Join-Path $toolRoot 'cargo'
  $env:RUSTUP_HOME = Join-Path $toolRoot 'rustup'
  # w64devkit + Rust GNU: rustc's self-contained libgcc_eh.a is needed when
  # linking proc-macro/build-script crates. We also copied it into w64devkit's
  # GCC library folder; LIBRARY_PATH makes the setup resilient after upgrades.
  $env:LIBRARY_PATH = (Join-Path $toolRoot 'rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained') + ';' + $env:LIBRARY_PATH
  $env:Path = (Join-Path $toolRoot 'w64devkit\w64devkit\bin') + ';' + (Join-Path $toolRoot 'cargo\bin') + ';' + $env:Path
  Write-Host 'IELTS-Lite dev toolchain ready (Rust GNU + w64devkit).' -ForegroundColor Green
} else {
  Write-Host 'Portable toolchain not found; using system cargo/gcc from PATH.' -ForegroundColor Yellow
}
