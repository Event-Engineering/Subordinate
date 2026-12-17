# Building from source

Needs [Rust](https://rustup.rs). The first build downloads ONNX Runtime (about 350 MB).

**macOS (Apple Silicon)**, with the Xcode Command Line Tools:

```bash
./scripts/build-macos.sh            # dist/Subordinate/Subordinate.app and dist/Subordinate-<version>.dmg
```

**Windows**, with Visual Studio Build Tools ("Desktop development with C++"), and
[Inno Setup 6](https://jrsoftware.org/isinfo.php) for the installer:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1 [-SkipModels]
```

**Companion module** (Node 22+): `scripts/build-companion.sh` builds `companion-module/` and refreshes
the copy embedded in the app (`assets/companion/`). Commit that copy when it changes.

## Releases

CI (`.github/workflows/build.yml`) builds and tests every push. Pushing a tag `vX.Y.Z` matching the
version in `Cargo.toml` publishes the installers, the Companion module and `latest.json`, which the
app's update check reads.

## How it works

```
audio ─► resample 16 kHz ─► Silero VAD ─► Nemotron or Moonshine ─► Parakeet second pass
                                                │
                     control window ◄───────────┴──► output window (key colour)
```

Rust throughout: ONNX Runtime on the CPU via `ort`, UI in [egui](https://github.com/emilk/egui).
Engines implement `SpeechEngine` in `src/engine/mod.rs`.

`SUB_SHOTS=<folder>` makes the app save a screenshot of each settings tab, for UI review
(`SUB_SHOTS_DELAY=<s>` waits first; with `--play speech.wav` that shows live captions).
