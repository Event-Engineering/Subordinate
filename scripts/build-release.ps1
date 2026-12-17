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

# installer (needs Inno Setup 6: winget install JRSoftware.InnoSetup)
$iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($iscc) {
    $version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"' | Select-Object -First 1).Matches.Groups[1].Value
    $redist = Join-Path $env:TEMP "vc_redist.x64.exe"
    if (-not (Test-Path $redist)) { Invoke-WebRequest -Uri "https://aka.ms/vs/17/release/vc_redist.x64.exe" -OutFile $redist -UseBasicParsing }
    & $iscc /Q "/DAppVersion=$version" "/DExe=$repo\target\release\subordinate.exe" "/DVcRedist=$redist" scripts\subordinate.iss
    if ($LASTEXITCODE -ne 0) { throw "installer build failed" }
    Write-Host "Installer: dist\Subordinate-$version-Setup-x64.exe" -ForegroundColor Green
} else {
    Write-Warning "Inno Setup 6 not found: skipping the installer (winget install JRSoftware.InnoSetup)"
}

if (-not $SkipModels) {
    & (Join-Path $dist "download-models.ps1") -Dest (Join-Path $dist "models")
    if ($LASTEXITCODE -ne 0) { throw "model download/verify failed" }
}
Write-Host "`nRelease ready: $dist" -ForegroundColor Green
Get-ChildItem $dist | Format-Table Name, Length
