<#
.SYNOPSIS
  Downloads and verifies the Subordinate speech models (SHA-256 pinned).

.EXAMPLE
  .\download-models.ps1                       # all models into .\models next to the exe
  .\download-models.ps1 -Dest D:\show\models  # custom folder
  .\download-models.ps1 -Engines nemotron     # primary engine only
  .\download-models.ps1 -VerifyOnly           # re-check files already on disk
#>
param(
    [string]$Dest = "",
    [ValidateSet("nemotron", "moonshine", "parakeet")]
    [string[]]$Engines = @("nemotron", "moonshine", "parakeet"),
    [switch]$VerifyOnly,
    [switch]$Force
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

if (-not $Dest) {
    # default: models\ beside the exe (script lives in the dist folder or in scripts\)
    $root = $PSScriptRoot
    if ((Split-Path $root -Leaf) -eq "scripts") { $root = Split-Path $root -Parent }
    $Dest = Join-Path $root "models"
}
New-Item -ItemType Directory -Force -Path $Dest | Out-Null
Write-Host "Model folder: $Dest"

# Nemotron Speech Streaming EN 0.6B, ONNX INT4 (pinned Hugging Face commit)
$NemoRev = "c5d3f9b11ddaf05ccd4b93e376a4f3fe1d414a39"
$NemoBase = "https://huggingface.co/Garnet-Owl/nemo-voice-typing-asr/resolve/$NemoRev"
$NemoDir = "nemotron-speech-streaming-en-0.6b-int4"
$NemoFiles = [ordered]@{
    "encoder.onnx"      = "89b7a08b5b1837bc1c8b3019ae0bc361cdce7250453b2daca6591473c8dd52b4"
    "encoder.onnx.data" = "1a7060f5bf919f3f76a48a0269b5134e2ce194e625206f238c4d4ed453093d0b"
    "decoder.onnx"      = "3bbf05aa83ef9942a24d15fb7bc395b55fa369b2aea2883ca71f457b77df7a9b"
    "decoder.onnx.data" = "cdeaea6b84d05747168ebc6fae03a58a7b66ebd65e3959f70c8df5bfd18276c0"
    "joint.onnx"        = "4d78d3a0affc978c698e4bb04440e80f35f878e7ed957390c8c148315e31072d"
    "joint.onnx.data"   = "a9c4504f7cce1935de59de7a8dfff87e7a710c37871286de6a978ff424f1f88f"
    "vocab.txt"         = "fbbb3ac65aebb9f0be6020f46f3e4d0ef326b85d852d7ab92db263798b27be34"
    "genai_config.json" = "05a7eb7cb0d9e1c0858c0624bf248beb3d1dfa1cef6d9a6effc01b479724423c"
    "LICENSE"           = "a6f5b307e3ff1acc20fa2fca4ff20fa19c2e2e605fa1f2993e434683803eb61f"
}
$VadSha = "a4a068cd6cf1ea8355b84327595838ca748ec29a25bc91fc82e6c299ccdc5808"

# Moonshine Streaming Medium (English), ORT format
$MoonUrl = "https://blob.handy.computer/moonshine-medium-streaming-en.tar.gz"
$MoonTarSha = "07a66f3bff1c77e75a2f637e5a263928a08baae3c29c4c053fc968a9a9373d13"
$MoonDir = "moonshine-medium-streaming-en"
$MoonFiles = [ordered]@{
    "frontend.ort"          = "378fe8a5d7090a1b9ab88bbb1fc95bde010cdd64ec23419350d2d23c675636e9"
    "encoder.ort"           = "a5f11167a62eef61787fe8410453257d6ddb8eba90af461a9604e5f2e93d5322"
    "adapter.ort"           = "16307442b7f4229f2f1511fc51b545cec9616e55872c588f3a297bbc6f4762ea"
    "cross_kv.ort"          = "354b9a955caeb768b528f447f0a36ce4b850ca7b4531900165df304d97904fba"
    "decoder_kv.ort"        = "fa67aa87521247f5bf44d3e44d4e4978e58c1f114249c3c6909c882624056715"
    "streaming_config.json" = "28e83b7a28e91472692a035e0dae3116422ae43aeb2bef5ed822c44ce89b88af"
    "tokenizer.bin"         = "6884b35fd6377d4c4d32336a0bc152f36b64d1e45b6503683cdc238250a8472d"
}

# Parakeet TDT 0.6B v2 (English), int8 ONNX: second pass (pinned Hugging Face commit)
$PkBase = "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v2-onnx/resolve/41d4fb3bd557d47b9d48e0af8160f2fe7d3c05b9"
$PkDir = "parakeet-tdt-0.6b-v2-int8"
$PkFiles = [ordered]@{
    "config.json" = "eaab520009b972fb278a2ecdadb80661031aac7d14cda8b23b6a89eefe1ddd1c"
    "vocab.txt" = "ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d"
    "nemo128.onnx" = "52a876971ab68a567d3654ae5790234601146ca2808381204e00fdc5b99a3c07"
    "decoder_joint-model.int8.onnx" = "17de74bc12c87e81556d22d811a836cdab8ff271ea4aedb66c8122422e692804"
    "encoder-model.int8.onnx" = "cae99be49f7c3534ca5325aa268a824cea7892041683d52e2827d6797b1da93f"
}

$script:Failures = @()

function Test-Sha([string]$Path, [string]$Expected) {
    if (-not (Test-Path $Path)) { return $false }
    $h = (Get-FileHash -Algorithm SHA256 -Path $Path).Hash.ToLowerInvariant()
    return ($h -eq $Expected)
}

function Get-File([string]$Url, [string]$Path) {
    $tmp = "$Path.part"
    $curl = Get-Command curl.exe -ErrorAction SilentlyContinue
    if ($curl) {
        # resumable, retries on flaky networks
        & $curl.Source -L --fail --retry 5 --retry-delay 3 -C - -o $tmp $Url
        if ($LASTEXITCODE -ne 0) { throw "curl failed ($LASTEXITCODE) for $Url" }
    } else {
        Invoke-WebRequest -Uri $Url -OutFile $tmp -UseBasicParsing
    }
    Move-Item -Force $tmp $Path
}

function Ensure-File([string]$Url, [string]$Path, [string]$Sha) {
    $name = Split-Path $Path -Leaf
    if (-not $Force -and (Test-Sha $Path $Sha)) {
        Write-Host "  OK      $name"
        return
    }
    if ($VerifyOnly) {
        Write-Host "  MISSING/BAD $name" -ForegroundColor Red
        $script:Failures += $Path
        return
    }
    Write-Host "  GET     $name"
    for ($i = 1; $i -le 3; $i++) {
        try {
            Get-File $Url $Path
            if (Test-Sha $Path $Sha) { Write-Host "  OK      $name"; return }
            Write-Warning "checksum mismatch for $name (attempt $i)"
            Remove-Item -Force $Path -ErrorAction SilentlyContinue
        } catch {
            Write-Warning "download error for ${name}: $_ (attempt $i)"
        }
    }
    Write-Host "  FAILED  $name" -ForegroundColor Red
    $script:Failures += $Path
}

if ($Engines -contains "nemotron") {
    Write-Host "`nNemotron Speech Streaming 0.6B (int4, ~730 MB)"
    $d = Join-Path $Dest $NemoDir
    New-Item -ItemType Directory -Force -Path $d | Out-Null
    foreach ($f in $NemoFiles.Keys) {
        Ensure-File "$NemoBase/$f" (Join-Path $d $f) $NemoFiles[$f]
    }
}

Write-Host "`nSilero VAD"
Ensure-File "$NemoBase/silero_vad.onnx" (Join-Path $Dest "silero_vad.onnx") $VadSha

if ($Engines -contains "moonshine") {
    Write-Host "`nMoonshine Streaming Medium (~200 MB)"
    $d = Join-Path $Dest $MoonDir
    $allOk = $true
    foreach ($f in $MoonFiles.Keys) { if (-not (Test-Sha (Join-Path $d $f) $MoonFiles[$f])) { $allOk = $false } }
    if ($allOk -and -not $Force) {
        foreach ($f in $MoonFiles.Keys) { Write-Host "  OK      $f" }
    } elseif ($VerifyOnly) {
        Write-Host "  MISSING/BAD moonshine files" -ForegroundColor Red
        $script:Failures += $d
    } else {
        $tar = Join-Path $Dest "moonshine-medium-streaming-en.tar.gz"
        Ensure-File $MoonUrl $tar $MoonTarSha
        if (Test-Sha $tar $MoonTarSha) {
            tar -xzf $tar -C $Dest
            if ($LASTEXITCODE -ne 0) { throw "tar extraction failed" }
            foreach ($f in $MoonFiles.Keys) {
                if (Test-Sha (Join-Path $d $f) $MoonFiles[$f]) { Write-Host "  OK      $f" }
                else { Write-Host "  BAD     $f" -ForegroundColor Red; $script:Failures += (Join-Path $d $f) }
            }
            Remove-Item -Force $tar
        }
    }
}

if ($Engines -contains "parakeet") {
    Write-Host "`nParakeet TDT 0.6B v2 second pass (int8, ~650 MB)"
    $d = Join-Path $Dest $PkDir
    New-Item -ItemType Directory -Force -Path $d | Out-Null
    foreach ($f in $PkFiles.Keys) {
        Ensure-File "$PkBase/$f" (Join-Path $d $f) $PkFiles[$f]
    }
}

# runtime prerequisite: Microsoft Visual C++ runtime
if (-not (Test-Path "$env:WINDIR\System32\vcruntime140.dll")) {
    Write-Warning "vcruntime140.dll not found: install the Microsoft Visual C++ Redistributable (x64) before the show."
}

Write-Host ""
if ($script:Failures.Count -gt 0) {
    Write-Host "FAILED: $($script:Failures.Count) item(s):" -ForegroundColor Red
    $script:Failures | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    exit 1
}
Write-Host "All model files present and verified." -ForegroundColor Green
exit 0
