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

## Deploying to a show machine

Download from the GitHub release:

| | |
|---|---|
| **Windows** | `…-windows-x64-setup.exe`: installs for the current user (no admin prompt), with Start menu and optional desktop shortcuts. Or `…-windows-x64-portable.zip` to run from any folder or USB stick. |
| **macOS** (Apple Silicon) | `…-macos-arm64.dmg`: open it and drag Subordinate to Applications. The first time, right-click the app and choose Open (it isn't notarised). |
| **Companion** | `…-companion-module.tgz`; see [Bitfocus Companion](#bitfocus-companion). |

The app is a single file. On first launch, a banner over the preview offers to download the speech
model (about 730 MB for Nemotron). **Settings → Engine → Models** lists every pack (Nemotron,
Moonshine, Parakeet) with Download, Cancel and Verify. Downloads resume if the connection drops,
every file is checked against a pinned SHA-256 before it's used, and the engine picks them up
without a restart. After that, no network is needed.

**Where things are kept.** Settings, logs and models live in the user data folder:

- macOS: `~/Library/Application Support/Subordinate`
- Windows: `%LOCALAPPDATA%\Subordinate`

Uninstalling leaves them in place, so reinstalling or updating keeps your settings and models.
**Settings → App → About** shows the folder in use.

**Portable mode.** If the folder holding the app (the `.exe`, or the folder holding `Subordinate.app`)
already contains `subordinate.toml`, a `models` folder or an empty file named `portable`, everything is
kept there instead. Use this for a show folder or USB stick prepared at the office: copy the app,
run it once with internet (or run the download script), then take the whole folder. Older show
folders work unchanged this way. `SUBORDINATE_HOME=<folder>` overrides both.
On a Mac, don't run a portable copy straight from Downloads: macOS runs it from a hidden read-only
copy, and the banner says so if that happens.

### Updates

Subordinate checks for a newer release in the background (15 seconds after it starts, then every
6 hours) and shows **Update … Available** in the header. Nothing installs by itself: open
**Settings → App → Updates**, press **Download**, then **Install and Restart**. Installing is refused
while captioning. Every download is checked against the SHA-256 in the release before it's used.

- macOS: the new app replaces the old one in place and restarts. If the app's folder isn't writable,
  the disk image opens for you to drag across instead.
- Windows (installed): the new installer runs silently and restarts the app.
- Windows (portable): the exe replaces itself in place and restarts.

Settings, models and logs are untouched. With no internet, the check fails silently. Turn it off
with **Check for updates automatically** (or `[updates] check = false`). `subordinate --update`
does the same from a terminal or a deployment script.

The app reads `latest.json` from the latest GitHub release (`[updates] url`). CI writes it when a
`v*` tag is pushed, and the tag must match the version in `Cargo.toml`. **The releases have to be
downloadable without signing in** for this to work, so a private repository needs its releases
published somewhere public, and `url` pointed there.

The download scripts below still work, for CI and for preparing machines with no internet at the venue.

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
     models\parakeet-tdt-0.6b-v2-int8\                (~650 MB, second pass)
     models\silero_vad.onnx
   ```
   The first build downloads the ONNX Runtime static library (~350 MB) once.
3. Copy `dist\Subordinate` to the show laptop. Once the models are in place, no network is needed.
   The laptop needs the **Microsoft Visual C++ Redistributable (x64)**. The script warns if it's missing.

**CI:** `.github/workflows/build.yml` builds and tests on `windows-latest` and `macos-latest` for every push and pull request,
then uploads `Subordinate-windows-x64` and `Subordinate-macos-arm64` as artifacts. On pushes to `main`,
a second job downloads the models (cached) and benches both engines on Windows TTS speech, and the macOS job does the same with `say`. Results are in the run summary.
Pushing a `v*` tag also attaches both zips to a GitHub release.

To re-verify models on the show laptop: `powershell -ExecutionPolicy Bypass -File download-models.ps1 -VerifyOnly`.

## Build (macOS, Apple Silicon)

1. Install Xcode Command Line Tools (`xcode-select --install`) and Rust from https://rustup.rs.
2. From the repo folder:
   ```bash
   ./scripts/build-macos.sh --models
   ```
   This makes `dist/Subordinate/` with `Subordinate.app`, `download-models.sh`, the README and `models/`.
   Settings, logs and `models/` live **beside** `Subordinate.app`, not inside it.
3. First launch: macOS asks for microphone access. Allow it. If it never asks, check
   System Settings → Privacy & Security → Microphone.
   A downloaded (CI) build is ad-hoc signed, not notarised: run `xattr -dr com.apple.quarantine Subordinate.app`
   once, or right-click → Open.

CLI on macOS: `Subordinate.app/Contents/MacOS/subordinate --bench speech.wav` (same flags as Windows).
Hotkeys run left to right in the action bar's order. Hold ⌘ (Ctrl on Windows) to see them on the buttons; each button's tooltip names its shortcut. F5–F9 need `fn` on a Mac keyboard, so Cmd+1–5 do the same (Ctrl+1–5 on Windows). They work while the control window has focus; the header warns when it doesn't. Holding a key never repeats. The header's status shows what the caption output is doing: Captioning, Hidden, Frozen, Test Pattern, Stopped or No Output. Subordinate can't tell whether the mixer has the key up, so it never claims to be on air. Settings apply live, including while captioning.
For the output, give the HDMI display its own Space (System Settings → Desktop & Dock → "Displays have separate Spaces" on),
and turn on Do Not Disturb. Intel Macs are not supported (no prebuilt ONNX Runtime).

## Run

Double-click `subordinate.exe`. On first launch it writes `subordinate.toml` next to the exe.
Every change in the control window is saved there automatically (about 1 s after the last edit) and loaded on start.
Logs roll daily in `logs\` next to the exe, keeping 14 days.

| Key | Action |
|-----|--------|
| F5 / ⌘1 | Start / stop captioning. While live, stopping needs a hold on the button or a second key press within 2 s |
| F6 / ⌘2 | Hide or show captions with a fade (`fade_ms`, default 500 ms, 0 cuts). Recognition and the transcript carry on while hidden |
| F7 / ⌘3 | Freeze the captions on the output. Unfreezing clears them and resumes live |
| F8 / ⌘4 | Clear captions now |
| F9 / ⌘5 | Test pattern on the output: frame edges, smooth ramps from the key colour to white and to black, a black-to-white ramp and grey steps for tuning the keyer, moving marker, info panel, sample captions. While live it needs a hold or a second press |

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

## Second pass (punctuation)

The streaming engine shows words as they're spoken but punctuates sparingly. With **Second pass** on
(Control window → Engine, on by default), each finished sentence is re-transcribed by Parakeet TDT 0.6B v2,
NVIDIA's most accurate English model of its size, and the line is replaced once with its text: full stops,
commas, question marks, and better words (numbers come out as digits, e.g. "Class of 2026").

- Cost: about 0.1–0.5 s more at the end of each sentence on Apple Silicon (expect 2–3× on a modest
  Windows laptop) and ~900 MB more RAM. Sentences longer than 20 s are cut first so this stays bounded.
- If the Parakeet files are missing, the app logs a warning and uses the streaming text alone.
- Config: `[engine] second_pass = true`, `parakeet_dir`. Bench: `--no-second-pass` / `--second-pass` to compare.

## Bitfocus Companion

The Subordinate Companion module controls captioning from a Stream Deck or any Companion surface,
with buttons that show what Subordinate is doing.

1. Get the module: **Settings → App → Save Companion Module** writes it to Downloads (it's built
   into the app), or take `…-companion-module.tgz` from the release.
2. In Companion: **Modules → Import module package**, and pick the file.
3. Add the **Event Engineering: Subordinate** connection. Subordinate announces itself on the network
   (Bonjour), so pick it from the list. If the list is empty, choose Manual and enter the address
   shown under **Settings → App → Companion**.
4. In the connection's **Presets** tab, drag the buttons onto a page.

Nothing needs setting in Subordinate. **Settings → App → Companion** shows each connected Companion.

Presets: Start captioning (hold to stop), Hide/Show captions, Freeze, Clear, Test pattern (hold to
show), plus Status, Latency, and alarms for No audio, Engine behind and Offline, and the Last caption
line. Stopping and the test pattern need a one-second hold, so a stray press can't take captions off
air. The module also has actions with Toggle/On/Off, boolean feedbacks and variables; its help page
in Companion lists them. Source: `companion-module/`; build it with `scripts/build-companion.sh`
(Node 22+), which also refreshes the copy embedded in the app (`assets/companion/`).

## Remote control (OSC)

Any OSC sender can drive Subordinate too (Companion's Generic OSC module, QLab, TouchOSC). It
listens on UDP port 9000 (all interfaces). Change the port, or turn remote control off, under
**Settings → App** (the port is under "Other OSC software") or `[osc]` in the config. A command with no
argument toggles; 1 or 0 sets on or off. The `/subordinate` prefix is optional.

| Address | Action |
|---|---|
| `/subordinate/captioning [1\|0]`, `/start`, `/stop` | Start or stop captioning |
| `/subordinate/captions [1\|0]`, `/show`, `/hide` | Fade captions in or out (the transcript carries on) |
| `/subordinate/freeze [1\|0]` | Hold captions |
| `/subordinate/blank [1\|0]` | Alias: 1 hides captions, 0 shows them |
| `/subordinate/testpattern [1\|0]` | Test pattern |
| `/subordinate/clear` | Clear captions |
| `/subordinate/status` | Reply once to the sender with the full state |
| `/subordinate/subscribe [port] [name]` | Send the state to the sender (or `port` on its address) on every change, for 60 s; renew to stay subscribed |
| `/subordinate/unsubscribe [port]` | Stop sending |

State messages are `/subordinate/state/<name>` with one argument: `captioning`, `captions`,
`freeze`, `testpattern`, `noaudio`, `behind` (int 0/1), `latency` (int ms), and `engine`, `status`,
`line`, `uptime`, `version` (strings). Subscribers get changes within a quarter of a second,
`uptime` every second, and everything every 5 seconds. For a sender that can't subscribe, set
**Feedback to** (`[osc] feedback = "host:port"`) to get the same stream at a fixed address.
The listener is advertised over Bonjour as `_subordinate._udp`.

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
10. On the mixer: set the chroma key on that input, then check the key is clean with **Hide Captions** (F6) on. It should key out entirely.
10b. Turn on the **Test pattern** (F9): check all four corner triangles have sharp tips (nothing cropped), tune the keyer on the background-to-white and background-to-black ramps, and check the marker moves smoothly.
10c. Press **F6** to check captions fade out and back in; set the fade time under Settings → Output (0 cuts).
    Line them up against the mixer's graphics and safe markers, check the key edges, then turn it off.
11. Speak a test sentence. Check that the text keys cleanly at programme size: no green fringe, outline intact,
    inside safe area, and not covering lower-third graphics. Adjust font size, outline, vertical position and margins live.
12. Check the timing: words appear while speaking, the line finishes about 0.6 s after the speaker stops, and the captions clear after the silence timeout.
13. Rehearse the buttons with the vision mixer operator: Hide (F6), Freeze (F7), Clear (F8), Stop/Start (F5).
14. Glance at Stats: RTF steady, queue lag under 200 ms, restarts 0. Leave the app running. Don't touch the HDMI display arrangement during the show.
15. Keep the mouse on the laptop screen. If anything looks wrong on air, **F6 (hide captions)** first, then investigate.

## Config reference (`subordinate.toml`)

The settings panel keeps to what you'd change on a show day. Fine-tuning lives only here: line spacing, roll-up time, box corner radius and padding, the speech-detection timings (`vad_hangover_ms`, `vad_min_speech_ms`, `vad_preroll_ms`; the panel's Sensitivity sets `vad_threshold`), the no-audio warning time and the meter's signal floor.

- `[audio]` `device` (empty = default), `channel` (0 = mix, 1..n), `gain_db`, `no_audio_warn_secs`, `silence_floor_dbfs`
- `[engine]` `kind`, `nemotron_dir`, `moonshine_dir`, `vad_model`, `threads` (0 = auto), `vad_threshold`,
  `vad_hangover_ms` (end-of-speech wait), `vad_preroll_ms`, `vad_min_speech_ms`, `autostart`, `second_pass`, `parakeet_dir`
- `[captions]` `display_index`, `display_name`, `font` (a listed family such as `Inter (built in)`, `Segoe UI`, `Arial`, or a .ttf/.otf path), `font_weight` (100–900; any value on a variable font, else the nearest installed weight), `font_size_px`, `outline_px`,
  `line_spacing`, `vertical_pos` (Position: bottom of the caption block, fraction of height), `safe_left`/`safe_right` (equal margins set by Width; top and bottom margins are retired and reset to 0)
  (fractions), `max_lines`, `silence_clear_secs`, `rollup_ms`, `fade_ms`, `hide_when_display_missing`
- `key_color` (`[r, g, b]`, default `[0, 255, 0]`): output background. Presets in the Output tab: green, blue, black, magenta.
- Background box (`[captions]`): `box_enabled`, `box_style` (`"line"` or `"block"`), `box_color` (`[r, g, b]`,
  colours close to the background are toned down), `box_opacity` (0–1), `box_pad_x_px`, `box_pad_y_px`, `box_radius_px`.
  Below 100% opacity the box is drawn as its colour mixed with the background colour, which a chroma keyer with
  shadow/transparency handling turns into a see-through box. Not every keyer does this well: check it on the mixer,
  and use 100% if the edges or tint look wrong.

Sizes are in output pixels, so they match what the mixer sees regardless of Windows scaling.

## Troubleshooting

- **Exe won't start, mentioning a missing DLL:** install the VC++ Redistributable (x64). DirectML.dll is delay-loaded and never used,
  but if Windows reports it missing, copy `DirectML.dll` from `target\release` next to the exe.
- **Engine "load failed":** run `download-models.ps1 -VerifyOnly`. Details are in `logs\`.
- **Output on the wrong screen:** pick it again in the control window, or use "Re-place output". Check `--list-displays`.
- **RTF too high:** use Nemotron, set `threads` to the number of physical cores (max 4–6), and use mains power.

**UI review screenshots:** run the binary with `SUB_SHOTS=<folder>` (optionally `SUB_SHOTS_SIZE=1280x800`, `SUB_SHOTS_PANEL=380`) and it saves the control window for each settings tab as PNGs, straight from the renderer, so no screen-recording permission is needed. This is a development aid; it opens the settings panel for the run.

## Licences

Code: MIT. Models (downloaded separately): Nemotron Speech Streaming weights are under the NVIDIA Open
Model License, with the ONNX packaging under MIT. Moonshine streaming models are MIT. Silero VAD is MIT.
Parakeet TDT 0.6B v2 is CC-BY-4.0 (NVIDIA; ONNX export by istupakov).

The control window follows the Event Engineering design system (design.eventdev.net). It has a light and a dark theme, set under `[ui] theme = "system" | "light" | "dark"`. Interface size (Settings → App) is Auto by default, growing text and controls with the window; `[ui] scale` fixes it (1.0–1.5, 0 = Auto). The Inter and Oxanium fonts (SIL OFL) and Lucide icons (ISC) are embedded; their licences are in `assets/fonts/`.

The logo (`assets/logo/`) is the Event Engineering four-square mark with its bottom row turned into two subtitle lines and one square dimmed: the subordinate. `make_logo.py` holds its geometry and regenerates the SVG, PNGs, the macOS `.icns` and the Windows `.ico` (needs Pillow). The in-app version is drawn from the same geometry in `theme::logo`.
