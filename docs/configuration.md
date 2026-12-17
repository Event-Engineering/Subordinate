# Configuration, engines and performance

## Where things are kept

Settings, logs and models are in `~/Library/Application Support/Subordinate` (Mac) or
`%LOCALAPPDATA%\Subordinate` (Windows). Settings → App → About opens the folder.

**Portable mode:** if the app's folder contains `subordinate.toml`, `models/` or an empty file named
`portable`, everything is kept there instead. Handy for a USB stick prepared at the office.

## Engines

| Engine | | Size |
|---|---|---|
| Nemotron Streaming 0.6B (default) | Fast; lines never rewrite themselves | 730 MB |
| Moonshine Streaming Medium | Lighter fallback | 290 MB |
| Parakeet TDT 0.6B v2 | Second pass for punctuation and numbers (on by default) | 650 MB |

Switch under Settings → Engine.

## Performance

```
subordinate --bench speech.wav [--engine moonshine] [--fast] [--no-second-pass]
```

Keep the real-time factor (RTF) under 0.5. On Apple Silicon Nemotron runs at about 0.17, with each
line final about 0.6 s after speech stops. Expect a modest Windows laptop to be 2–3× slower. On a Mac
the command is `Subordinate.app/Contents/MacOS/subordinate`.

## subordinate.toml

Most settings are in the app. These are only in the file:

- `[captions]` `line_spacing`, `rollup_ms`, `box_radius_px`, `box_pad_x_px`, `box_pad_y_px`
- `[engine]` `threads` (0 = auto), `vad_hangover_ms`, `vad_min_speech_ms`, `vad_preroll_ms`
- `[audio]` `no_audio_warn_secs`, `silence_floor_dbfs`
- `[updates]` `check`, `url`

Sizes are in output pixels.

## Troubleshooting

- **Windows: missing DLL.** Install the [Visual C++ runtime](https://aka.ms/vs/17/release/vc_redist.x64.exe)
  (the installer does this; the portable zip doesn't).
- **Engine "load failed".** Settings → Engine → Models → Verify. Logs are in the data folder.
- **Captions on the wrong screen.** Pick the display again, or press Re-place Output.
- **Companion can't find Subordinate.** Use Manual with the address from Settings → App, and allow UDP 9000.
