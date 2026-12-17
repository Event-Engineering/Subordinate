<#
.SYNOPSIS
  Builds the release exe and assembles dist\Subordinate (exe + scripts + models).
  Run from the repo root in a "Developer PowerShell" or any shell with the Rust MSVC toolchain.
#>
param([switch]$SkipModels)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
Set-Location $repo

cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$dist = Join-Path $repo "dist\Subordinate"
New-Item -ItemType Directory -Force -Path $dist | Out-Null
Copy-Item -Force "target\release\subordinate.exe" $dist
Copy-Item -Force "scripts\download-models.ps1" $dist
Copy-Item -Force "README.md" $dist

if (-not $SkipModels) {
    & (Join-Path $dist "download-models.ps1") -Dest (Join-Path $dist "models")
    if ($LASTEXITCODE -ne 0) { throw "model download/verify failed" }
}
Write-Host "`nRelease ready: $dist" -ForegroundColor Green
Get-ChildItem $dist | Format-Table Name, Length
