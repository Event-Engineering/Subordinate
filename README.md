# Subordinate — offline live captions for a keyed HDMI output

Captions speech from a USB audio interface in real time, fully offline on CPU, and draws white
outlined text on a pure `#00FF00` full-screen window for the vision mixer's chroma key.

```
USB interface ─► cpal capture ─► channel pick / gain ─► resample 16 kHz ─► Silero VAD
                                                                              │ speech only
                       control window ◄── events ◄── engine (Nemotron | Moonshine)
                       output window (HDMI, #00FF00) ◄┘
```

- **Engines** (swappable live, behind the `SpeechEngine` trait in `src/engine/mod.rs`):
  - **Nemotron Speech Streaming 0.6B, int4 ONNX** (default): cache-aware 560 ms chunks, greedy RNN-T.
    Words are only ever appended, so partials never rewrite themselves. Output is punctuated and cased.
  - **Moonshine Streaming Medium** (fallback): incremental encoder. The decoder re-runs over the
    utterance for partials, with an adaptive interval so it stays within CPU budget.
- **Crates checked first.** `transcribe-rs` (0.3.12, maintained) supports Moonshine Streaming, but
  only through a whole-buffer `transcribe()` call, so it can't give incremental partials, and it
  has no Nemotron. `speechcore` (0.3.1) is young, captures through PortAudio, works on VAD
  segments, and lists Windows as untested. So both engines are written directly on `ort`
  (ONNX Runtime 1.31, statically linked), with the CPU execution provider forced.

## Build (Windows)

1. Install the Rust toolchain from https://rustup.rs (the default `x86_64-pc-windows-msvc`), plus
   **Visual Studio Build Tools** with the "Desktop development with C++" workload.
2. In PowerShell, from the repo folder:
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1
   ```
   This runs `cargo build --release`, then assembles `dist\Subordinate\`, downloads the models and
   checks them against pinned SHA-256 hashes:
   ```
   dist\Subordinate\
     subordinate.exe
     download-models.ps1
     README.md
     models\nemotron-speech-streaming-en-0.6b-int4\   (~730 MB)
     models\moonshine-medium-streaming-en\            (~300 MB)
     models\silero_vad.onnx
   ```
   The first build downloads the ONNX Runtime static library (~350 MB) once.
3. Copy `dist\Subordinate` to the show laptop. Once the models are in place, no network is needed.
   The laptop needs the **Microsoft Visual C++ Redistributable (x64)**. The script warns if it's missing.

To re-verify models on the show laptop: `powershell -ExecutionPolicy Bypass -File download-models.ps1 -VerifyOnly`.

## Run

Double-click `subordinate.exe`. On first launch it writes `subordinate.toml` next to the exe.
Every change in the control window is saved there automatically (about 1 s after the last edit) and loaded on start.
Logs roll daily in `logs\` next to the exe, keeping 14 days.

| Key | Action |
|-----|--------|
| F5 | Start / stop captioning (output clears to green when stopped) |
| F6 | Freeze on-air captions. Unfreezing clears them and resumes live. |
| F7 | Clear captions now |
| F8 | Blank to green (recognition keeps running; un-blank shows current text) |

Hotkeys work while the control window has focus. Each one also has a button.

Rehearsal without a speaker: `subordinate.exe --play speech.wav` runs the whole app with a looping WAV as the input.

Other CLI: `--list-devices`, `--list-displays`, `--help`.

## Switching engines

- **Live:** Control window → Engine → pick one. The new model loads in a second or two. The output stays clean
  green meanwhile, and the choice is saved.
- **Config:** in `subordinate.toml`, set `[engine] kind = "nemotron"` or `"moonshine"`.
- **Bench:** add `--engine moonshine` (doesn't change the config).
- Model folders are `engine.nemotron_dir` / `engine.moonshine_dir`. Another Moonshine streaming
  size (for example `moonshine-small-streaming-en`, same file layout) can be dropped in by pointing
  `moonshine_dir` at it.

## Benchmark mode

```powershell
.\subordinate.exe --bench C:\audio\speech.wav | Tee-Object bench-nemotron.txt
.\subordinate.exe --bench C:\audio\speech.wav --engine moonshine | Tee-Object bench-moonshine.txt
.\subordinate.exe --bench live --seconds 120 --device "Focusrite USB" --channel 1 | Tee-Object bench-live.txt
```

Piping (`| Tee-Object` or `| Out-Host`) makes PowerShell wait for the GUI-subsystem exe and capture its output.
WAV input is paced in real time by default, which gives true latency and CPU figures. Add `--fast` for throughput only.
It prints each final line with its latency, then:
RTF (VAD+engine and engine-only), CPU % of the whole machine (mean/max), RAM (start/end/peak), end-of-speech → final
latency (mean/p95/max, which includes the VAD hangover), finalize compute time, and the transcript.

Reference figures from the dev machine (Apple Silicon, 4 ORT threads, `--fast`, 9.3 min of TTS speech).
Expect a modest x86 laptop to be roughly 2–3× slower, which is why the bench exists:

| Engine | RTF | End-of-speech → final | RAM start / end |
|--------|-----|-----------------------|-----------------|
| Nemotron int4 | 0.17 | ~610 ms (500 ms is VAD hangover) | 1.1 GB / 0.9 GB |
| Moonshine medium | 0.40 | ~850 ms (500 ms is VAD hangover) | 1.0 GB / 1.0 GB |

Guide: keep RTF under ~0.5 on the show laptop. If Nemotron is over that, try `threads = 4` (or 2) in the
config, and plug the laptop into mains power on the "Best performance" power mode.

## Robustness

- **Engine failure or panic:** the engine is dropped and the output clears to green, then the
  engine reloads with backoff (shown as Restarts in Stats).
- **Audio device drop:** capture reopens when the stream errors or goes 2 s without callbacks, and
  retries every second until the device is back. A NO AUDIO banner shows after `no_audio_warn_secs`
  below `silence_floor_dbfs`.
- **Falling behind:** if audio queues for more than 2.5 s, the backlog is dropped and counted as an overrun, so latency can't creep up.
- **Bounded memory:** utterances are cut at 45 s (Nemotron) / 10 s (Moonshine), caption history is
  12 lines, transcript 400 lines, stats rings 200 entries. RAM was flat over the 9-minute soak tests above.
- **Output window:** borderless, always on top, no taskbar entry, cursor hidden. It's placed by
  display device name, so it survives re-enumeration. If that display disappears the window
  closes (it never falls back onto the laptop screen) and reopens when the display returns.
- **No dialogs:** Windows error and crash dialogs are suppressed, and panics are logged with a backtrace.
  Sleep and screen-off are blocked while the app runs.

## Pre-show checklist (audio in → keyed output)

**Laptop setup (day before)**
1. Mains power, Windows power mode "Best performance", sleep and screen-off set to Never.
2. Focus assist / Do not disturb **on**. Turn off Windows Update active hours or pause updates. Close Teams, OneDrive and backup tools.
3. Display settings: laptop screen is **primary** (so toasts appear there), HDMI is *Extend*, at the
   mixer's format (for example 1920×1080 @ 50/59.94 Hz). Note the HDMI scale %.
   Taskbar settings: untick "Show my taskbar on all displays".
4. `download-models.ps1 -VerifyOnly` passes.
5. `subordinate.exe --bench <sample speech>.wav` on **this** laptop: RTF < 0.5, no errors. Do it again with mains unplugged to know the margin.

**At the venue**
6. Connect the USB interface *before* launching. Feed: speech mic / desk aux, post-fader, clean of music if possible.
7. Launch `subordinate.exe`. In the control window choose the **audio input** and the **channel** carrying speech.
   Talk into the lectern mic: the meter peaks around −18 to −6 dBFS, and SPEECH lights while talking.
   Adjust desk send or `gain dB`.
8. Pull the USB cable for 5 s, then reconnect. NO AUDIO appears, the status says waiting, then audio recovers by itself.
9. Choose the **output display** (HDMI). The control window shows no warnings, and the mixer input shows solid green.
10. On the mixer: set the chroma key on that input, then check the key is clean with **Blank** (F8) on. It should key out entirely.
11. Speak a test sentence. Check that the text keys cleanly at programme size: no green fringe, outline intact,
    inside safe area, and not covering lower-third graphics. Adjust font size, outline, vertical position and margins live.
12. Check the timing: words appear while speaking, the line finishes about 0.6 s after the speaker stops, and the captions clear after the silence timeout.
13. Rehearse the buttons with the vision mixer operator: Freeze (F6), Clear (F7), Blank (F8), Stop/Start (F5).
14. Glance at Stats: RTF steady, queue lag under 200 ms, restarts 0. Leave the app running. Don't touch the HDMI display arrangement during the show.
15. Keep the mouse on the laptop screen. If anything looks wrong on air, **F8 (blank)** first, then investigate.

## Config reference (`subordinate.toml`)

- `[audio]` `device` (empty = default), `channel` (0 = mix, 1..n), `gain_db`, `no_audio_warn_secs`, `silence_floor_dbfs`
- `[engine]` `kind`, `nemotron_dir`, `moonshine_dir`, `vad_model`, `threads` (0 = auto), `vad_threshold`,
  `vad_hangover_ms` (end-of-speech wait), `vad_preroll_ms`, `vad_min_speech_ms`, `autostart`
- `[captions]` `display_index`, `display_name`, `font` (a listed bold font, or a .ttf path), `font_size_px`, `outline_px`,
  `line_spacing`, `vertical_pos` (bottom of block, fraction of height), `safe_left/right/top/bottom`
  (fractions), `max_lines`, `silence_clear_secs`, `rollup_ms`, `hide_when_display_missing`

Sizes are in output pixels, so they match what the mixer sees regardless of Windows scaling.

## Troubleshooting

- **Exe won't start, mentioning a missing DLL:** install the VC++ Redistributable (x64). DirectML.dll is delay-loaded and never used,
  but if Windows reports it missing, copy `DirectML.dll` from `target\release` next to the exe.
- **Engine "load failed":** run `download-models.ps1 -VerifyOnly`. Details are in `logs\`.
- **Output on the wrong screen:** pick it again in the control window, or use "Re-place output". Check `--list-displays`.
- **RTF too high:** use Nemotron, set `threads` to the number of physical cores (max 4–6), and use mains power.

## Licences

Code: MIT. Models (downloaded separately): Nemotron Speech Streaming weights are under the NVIDIA Open
Model License, with the ONNX packaging under MIT. Moonshine streaming models are MIT. Silero VAD is MIT.
