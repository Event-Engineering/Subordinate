# Subordinate

**Offline live captions for live events.** Subordinate turns speech from a microphone or mixing desk
into captions in real time, and shows them full screen on a second display over a solid key colour,
ready for a vision mixer to key over the programme. It runs entirely on the computer's CPU: no
cloud service, no subscription, and nothing leaves the building.

[![Build](https://github.com/Event-Engineering/Subordinate/actions/workflows/build.yml/badge.svg)](https://github.com/Event-Engineering/Subordinate/actions/workflows/build.yml)

- **Fast:** words appear as they're spoken, and each line is final about 0.6 s after the speaker stops.
- **Readable:** NVIDIA Nemotron streaming recognition, then a second pass with Parakeet for
  punctuation, casing and numbers ("Class of 2026").
- **Made for the vision mixer:** green, blue, black or magenta key colour; outlined text or a
  background box; a test pattern for lining up the keyer.
- **Built for show day:** one-key hide, freeze and clear; it recovers from audio and engine faults by
  itself, and won't let a stray key press take captions off air.
- **Remote control:** a [Bitfocus Companion](#bitfocus-companion) module with ready-made buttons,
  plus [OSC](#osc) for anything else.
- **Offline after setup:** the app downloads its speech models once (about 1.4 GB), then needs no network.

## Contents

- [Download and install](#download-and-install)
- [Using Subordinate](#using-subordinate)
- [Show-day checklist](#show-day-checklist)
- [Remote control](#remote-control)
- [Updates](#updates)
- [Engines and performance](#engines-and-performance)
- [Configuration](#configuration)
- [Troubleshooting](#troubleshooting)
- [Building from source](#building-from-source)
- [How it works](#how-it-works)
- [Licences](#licences)

## Download and install

Get the latest version from [Releases](https://github.com/Event-Engineering/Subordinate/releases/latest).

| | Download | |
|---|---|---|
| **Windows** 10 or 11, 64-bit | `…-windows-x64-setup.exe` | Installs for the current user, no admin needed. |
| | `…-windows-x64-portable.zip` | Runs from any folder or USB stick (see [portable mode](#where-settings-and-models-are-kept)). |
| **macOS** 13.4 or later, Apple Silicon | `…-macos-arm64.dmg` | Open it and drag Subordinate to Applications. |
| **Bitfocus Companion** | `…-companion-module.tgz` | Optional; see [Bitfocus Companion](#bitfocus-companion). |

**First launch.** A banner offers to download the speech models (about 1.4 GB, once). Downloads
resume if the connection drops, and every file is checked against a pinned SHA-256 before use.
**Settings → Engine → Models** lists each model with Download, Cancel and Verify.

On a Mac, the first launch needs a right-click on the app and **Open**, because the app isn't
notarised by Apple. macOS then asks for microphone access: allow it (or later, under System Settings →
Privacy & Security → Microphone). Intel Macs aren't supported.

### Where settings and models are kept

Settings, logs and models live in your user data folder, so the app itself is a single file and
updating or reinstalling keeps everything:

- macOS: `~/Library/Application Support/Subordinate`
- Windows: `%LOCALAPPDATA%\Subordinate`

**Settings → App → About** shows the folder in use and opens it.

**Portable mode.** If the folder holding the app (the `.exe`, or the folder holding `Subordinate.app`)
contains `subordinate.toml`, a `models` folder or an empty file named `portable`, everything is kept
there instead. Use it to prepare a show folder or USB stick at the office and take it to a venue with
no internet. On a Mac, don't run a portable copy straight from Downloads: macOS runs it from a
read-only location (the app warns you). `SUBORDINATE_HOME=<folder>` overrides both.

## Using Subordinate

The control window shows a preview of the output, the live transcript and an input meter, with
settings in a panel on the right. Changes apply immediately, including while captioning, and save
by themselves.

1. **Settings → Input:** choose the audio input and the channel carrying speech.
2. **Settings → Output:** choose the display for the captions. The output window covers it, borderless,
   with no cursor.
3. Press **Start Captioning**.

| Key | Button | |
|---|---|---|
| F5 or Ctrl/⌘+1 | Start / Stop Captioning | Stopping needs the button held, or a second key press within 2 s. |
| F6 or Ctrl/⌘+2 | Hide / Show Captions | Fades the captions out or in (0.5 s by default; Settings → Output). Recognition and the transcript carry on. |
| F7 or Ctrl/⌘+3 | Freeze | Holds the captions on screen. Unfreezing clears them and resumes. |
| F8 or Ctrl/⌘+4 | Clear | Clears the captions now. |
| F9 or Ctrl/⌘+5 | Test Pattern | For lining up the keyer. While captioning, it needs a hold or a second press. |

Hold Ctrl (⌘ on a Mac) to see the shortcuts on the buttons. On a Mac keyboard the F-keys need `fn`,
so ⌘+1–5 are easier. Hotkeys work while the control window has focus; the header warns when it hasn't.

The header shows what the output is doing: **Captioning**, **Hidden**, **Frozen**, **Test Pattern**,
**Stopped** or **No Output**, with the latency of the last line. Problems such as **No Audio** or
**Engine Falling Behind** appear beside it. Subordinate can't tell whether the mixer has the key up,
so it never claims to be on air.

**The test pattern** shows a frame around the edge with a triangle pointing into each corner (to
check nothing is cropped), ramps from the key colour to white and to black for tuning the keyer,
a black-to-white ramp and grey steps, and a moving marker.

**Caption style** (Settings → Text): font, weight, size, outline, number of lines, position and width,
how long captions stay after speech stops, and an optional background box.

**Rehearsing without a speaker:** `subordinate --play speech.wav` runs the app with a looping WAV
file as the input.

**Command line:** on Windows the commands in this README use `subordinate.exe` in the install folder;
on a Mac, `Subordinate.app/Contents/MacOS/subordinate`. `subordinate --help` lists them all.

## Show-day checklist

**The day before (on the show computer)**

1. Mains power and the best-performance power mode; sleep and screen-off set to never (Subordinate
   also blocks sleep while it runs).
2. Do Not Disturb / Focus on. Pause system updates. Close Teams, OneDrive and backup tools.
3. Displays: the laptop screen is **primary** (so notifications land there), the output display is
   **extended**, at the mixer's format (for example 1920×1080 at 50 or 59.94 Hz). On Windows, untick
   "Show my taskbar on all displays". On a Mac, turn on "Displays have separate Spaces".
4. Settings → Engine → Models: **Verify** passes.
5. Run `subordinate --bench <speech>.wav` on **this** computer: the real-time factor (RTF) should be
   under 0.5. Repeat on battery to know your margin. See [Performance](#performance).

**At the venue**

6. Connect the audio interface before launching. Ideally a speech-only feed: lectern mics, post-fader,
   without music.
7. Choose the audio input and channel. Speak into the mic: the meter peaks around −18 to −6 dBFS and
   lights up for speech. Adjust the desk send or **Gain**.
8. Pull the audio cable for 5 seconds and reconnect it: **No Audio** appears, then clears by itself.
9. Choose the output display. The mixer input should show solid key colour.
10. On the mixer, set up the key. With **Hide Captions** (F6) on, the input should key out entirely.
11. Turn on the **Test Pattern** (F9). Check that all four corner triangles have sharp tips (nothing
    cropped), tune the keyer on the ramps, check the marker moves smoothly, then turn it off.
12. Press F6 to check the captions fade out and back in.
13. Speak a test sentence. Check the text keys cleanly at programme size (no fringe, outline intact)
    and doesn't cover lower thirds or other graphics. Adjust size, outline and position live.
14. Check the timing: words appear while speaking, each line is final about 0.6 s after the speaker
    stops, and captions clear after the silence timeout.
15. Rehearse the buttons with the vision mixer operator: Hide (F6), Freeze (F7), Clear (F8), Stop/Start (F5).
16. Check the stats line at the top right (hover for detail): RTF steady, no faults. Don't change the
    display arrangement during the show.
17. If anything looks wrong on air, **hide captions (F6) first**, then investigate.

## Remote control

### Bitfocus Companion

The Subordinate module for [Bitfocus Companion](https://bitfocus.io/companion) controls captioning from
a Stream Deck or any Companion surface, with buttons that show what Subordinate is doing.

1. Get the module: **Settings → App → Save Companion Module** saves it to Downloads (it's built into
   the app), or download `…-companion-module.tgz` from the release.
2. In Companion: **Modules → Import module package**, and choose the file.
3. Add the **Event Engineering: Subordinate** connection. Subordinate announces itself on the network,
   so pick it from the list. If the list is empty (some networks block discovery), choose Manual and
   enter the address shown under **Settings → App → Companion**.
4. In the connection's **Presets** tab, drag the buttons onto a page.

Nothing needs setting in Subordinate, and **Settings → App → Companion** shows each connected Companion.

| Preset | |
|---|---|
| Start captioning | Press to start; hold for 1 s to stop |
| Hide / show captions, Freeze, Clear | Press |
| Test pattern | Hold for 1 s to show; press to hide |
| Status, Latency | State and latency, coloured by condition |
| No audio, Engine behind, Offline | Alarms that turn red |
| Last caption line | A small confidence monitor |

Stopping and the test pattern need a hold, so a stray press can't take captions off air. The module
also has actions (Toggle, On or Off), feedbacks and variables; its help page in Companion lists them.

### OSC

Any OSC sender can control Subordinate (QLab, TouchOSC, or Companion's Generic OSC module). It
listens on UDP port 9000, on every network interface. Change the port, or turn remote control off,
under **Settings → App**. A command with no argument toggles; `1` or `0` sets on or off. The
`/subordinate` prefix is optional.

| Address | Action |
|---|---|
| `/subordinate/captioning [1\|0]`, `/start`, `/stop` | Start or stop captioning |
| `/subordinate/captions [1\|0]`, `/show`, `/hide` | Fade captions in or out (the transcript carries on) |
| `/subordinate/freeze [1\|0]` | Hold the captions |
| `/subordinate/blank [1\|0]` | Alias: 1 hides captions, 0 shows them |
| `/subordinate/testpattern [1\|0]` | Test pattern |
| `/subordinate/clear` | Clear the captions |
| `/subordinate/status` | Reply once to the sender with the full state |
| `/subordinate/subscribe [port] [name]` | Send the state to the sender (or to `port` at its address) on every change, for 60 s; renew to stay subscribed |
| `/subordinate/unsubscribe [port]` | Stop sending |

State messages are `/subordinate/state/<name>` with one argument: `captioning`, `captions`,
`freeze`, `testpattern`, `noaudio` and `behind` (int 0/1), `latency` (int, ms), and `engine`,
`status`, `line`, `uptime` and `version` (strings). Subscribers get changes within a quarter of a
second, `uptime` every second, and the full state every 5 seconds. For software that can't
subscribe, set **Feedback to** (under "Other OSC software", or `[osc] feedback = "host:port"`) to
receive the same messages at a fixed address. The service is advertised over Bonjour/mDNS as
`_subordinate._udp`.

## Updates

Subordinate checks for a new release in the background (shortly after it starts, then every 6 hours)
and shows **Update Available** in the header. **Nothing installs by itself**: open
**Settings → App → Updates**, press **Download**, then **Install and Restart**. Installing is refused
while captioning, and every download is checked against the release's SHA-256 first.

- macOS: the new app replaces the old one and restarts. If its folder isn't writable, the disk image
  opens for you to drag across.
- Windows: the installer runs silently and restarts the app; a portable copy replaces its own `.exe`.

Settings and models are kept. Without internet, the check fails quietly. Turn it off under
**Settings → App → Updates** (or `[updates] check = false`); `subordinate --update` checks and
installs from a terminal or deployment script.

## Engines and performance

| Engine | | Download |
|---|---|---|
| **Nemotron** Speech Streaming 0.6B, int4 (default) | Streams in 560 ms chunks; words are only ever appended, so partial lines never rewrite themselves. Punctuated and cased. | ~730 MB |
| **Moonshine** Streaming Medium (fallback) | Lighter; partial lines may revise as the speaker continues. | ~290 MB |
| **Parakeet** TDT 0.6B v2 (second pass) | Re-transcribes each finished sentence once, for better punctuation, words and numbers. | ~650 MB |

Switch engines live under **Settings → Engine**; the output stays clean while the new model loads.
**Second pass** (on by default) adds about 0.1–0.5 s at the end of each sentence on Apple Silicon
(expect 2–3× on a modest Windows laptop) and about 900 MB of RAM. If its model is missing, the
streaming text is used alone.

### Performance

Test the show computer before relying on it:

```
subordinate --bench speech.wav                        # Nemotron, real-time paced
subordinate --bench speech.wav --engine moonshine
subordinate --bench live --seconds 120 --device "Focusrite USB" --channel 1
```

It prints each line with its latency, then the real-time factor (RTF: processing time ÷ audio time),
CPU, RAM, end-of-speech-to-final latency (mean, p95, max) and the transcript. `--fast` skips real-time
pacing for a throughput figure; `--no-second-pass` compares without Parakeet. On Windows, pipe the
output (`| Tee-Object bench.txt`) so PowerShell waits for it.

Reference (Apple Silicon, 4 threads, `--fast`, 9.3 minutes of synthesised speech):

| Engine | RTF | End of speech → final line | RAM |
|---|---|---|---|
| Nemotron int4 | 0.17 | ~610 ms (500 ms is the end-of-speech wait) | ~1 GB |
| Moonshine medium | 0.40 | ~850 ms (500 ms is the end-of-speech wait) | ~1 GB |

Keep the RTF under about 0.5 on the show computer. If it's higher, use mains power and the
best-performance power mode, or set `threads` in the config to the number of physical cores (4–6).

### Reliability

- **Engine failure:** the output clears to the key colour and the engine reloads, with backoff.
- **Audio device lost:** capture reopens by itself once the device is back; **No Audio** shows meanwhile.
- **Falling behind:** if more than 2.5 s of audio queues up, the backlog is dropped, so latency can't creep.
- **Bounded memory:** long utterances are cut (45 s Nemotron, 10 s Moonshine) and all histories are
  capped. RAM stays flat over long runs.
- **Output display lost:** the output window closes rather than falling back onto the laptop screen,
  and reopens when the display returns. It's matched by display name, so reconnecting is safe.
- **No pop-ups:** Windows error dialogs are suppressed; faults are logged with a backtrace.

## Configuration

Settings save to `subordinate.toml` in the [data folder](#where-settings-and-models-are-kept) about a
second after each change. The settings panel covers what you'd change on a show day; a few fine
adjustments exist only in the file: line spacing, roll-up time, box corner radius and padding, the
speech-detection timings (`vad_hangover_ms`, `vad_min_speech_ms`, `vad_preroll_ms`; the panel's
Sensitivity sets `vad_threshold`), the no-audio warning time and the meter's signal floor.

- `[audio]` `device` (empty = default), `channel` (0 = mix, 1…n), `gain_db`, `no_audio_warn_secs`, `silence_floor_dbfs`
- `[engine]` `kind` (`"nemotron"` or `"moonshine"`), `nemotron_dir`, `moonshine_dir`, `parakeet_dir`, `vad_model`,
  `threads` (0 = auto), `vad_threshold`, `vad_hangover_ms`, `vad_preroll_ms`, `vad_min_speech_ms`, `autostart`, `second_pass`
- `[captions]` `display_index`, `display_name`, `font` (a listed family such as `Inter (built in)`, or a .ttf/.otf path),
  `font_weight` (100–900), `font_size_px`, `outline_px`, `line_spacing`, `vertical_pos` (bottom of the caption block,
  as a fraction of the height), `safe_left`/`safe_right` (set together by Width), `max_lines`, `silence_clear_secs`,
  `rollup_ms`, `fade_ms`, `hide_when_display_missing`, `key_color` (`[r, g, b]`, default `[0, 255, 0]`)
- Background box, in `[captions]`: `box_enabled`, `box_style` (`"line"` or `"block"`), `box_color`, `box_opacity` (0–1),
  `box_pad_x_px`, `box_pad_y_px`, `box_radius_px`. Below 100% opacity the box is drawn as its colour mixed with the
  key colour, which a keyer with shadow handling turns into a see-through box. Not every keyer does this well, so check
  it on the mixer.
- `[osc]` `enabled`, `port`, `feedback`
- `[updates]` `check`, `url`
- `[ui]` `theme` (`"system"`, `"light"` or `"dark"`), `scale` (0 = auto, or 1.0–1.5)

Sizes are in output pixels, so they match what the mixer sees whatever the display scaling.
Another Moonshine streaming size with the same file layout can be used by pointing `moonshine_dir` at it.

## Troubleshooting

- **The Windows app won't start, mentioning a missing DLL:** install the
  [Microsoft Visual C++ Redistributable (x64)](https://aka.ms/vs/17/release/vc_redist.x64.exe). The
  installer does this for you; the portable zip doesn't.
- **Engine "load failed":** Settings → Engine → Models → **Verify**, and download anything missing.
  Details are in `logs` in the data folder.
- **Captions on the wrong screen:** choose the display again under Settings → Output, or press
  **Re-place Output**. `subordinate --list-displays` lists them.
- **RTF too high or captions lagging:** see [Performance](#performance).
- **Companion can't find Subordinate:** choose Manual in the connection and enter the address from
  Settings → App → Companion. Check that a firewall allows UDP on port 9000.

## Building from source

**Windows:** install [Rust](https://rustup.rs) (the default `x86_64-pc-windows-msvc` toolchain) and
Visual Studio Build Tools with "Desktop development with C++". Then, in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1 [-SkipModels]
```

This builds `dist\Subordinate\` (the exe and the model download script), downloads and verifies the
models into it (a portable folder), and builds the installer if [Inno Setup 6](https://jrsoftware.org/isinfo.php)
is installed.

**macOS (Apple Silicon):** install the Xcode Command Line Tools (`xcode-select --install`) and
[Rust](https://rustup.rs). Then:

```bash
./scripts/build-macos.sh [--models]
```

This builds `dist/Subordinate/Subordinate.app` (ad-hoc signed) and `dist/Subordinate-<version>.dmg`;
`--models` also downloads the models beside the app, making a portable folder.

The first build downloads the ONNX Runtime static library (about 350 MB) once. The models can also be
fetched with `scripts/download-models.ps1` / `download-models.sh` (add `-VerifyOnly` / `--verify-only`
to check them), which is handy for preparing machines with no internet at the venue.

**Companion module:** `scripts/build-companion.sh` (Node 22 or later) builds, tests and packages
`companion-module/`, and refreshes the copy embedded in the app (`assets/companion/`); commit that copy
when it changes.

**CI and releases:** `.github/workflows/build.yml` builds and tests on Windows and macOS for every push
and pull request, builds the installers and the Companion module, and on pushes to `main` benchmarks
both engines on synthesised speech (results in the run summary). Pushing a tag `vX.Y.Z` that matches
the version in `Cargo.toml` publishes a release with the installers, the Companion module and
`latest.json`, which the app's update check reads.

**UI screenshots:** run the app with `SUB_SHOTS=<folder>` (optionally `SUB_SHOTS_SIZE=1280x800` and
`SUB_SHOTS_PANEL=380`) and it saves the control window with each settings tab open as PNGs, straight
from the renderer.

## How it works

```
audio interface ─► capture ─► channel pick, gain ─► resample to 16 kHz ─► Silero VAD
                                                                            │ speech only
           control window ◄── caption events ◄── engine (Nemotron | Moonshine) ─► Parakeet second pass
           output window (key colour) ◄──┘
```

Everything is Rust. The engines run on [ONNX Runtime](https://onnxruntime.ai) through the `ort`
crate, statically linked, on the CPU. Each engine implements the `SpeechEngine` trait in
`src/engine/mod.rs`. Existing Rust speech crates were considered first, but none offered incremental
partial results for both engines with tested Windows support. The UI is
[egui](https://github.com/emilk/egui).

## Licences

Subordinate and its Companion module are MIT licensed: see [LICENSE](LICENSE).

The models are downloaded separately and have their own licences: Nemotron Speech Streaming weights
are under the NVIDIA Open Model License (ONNX packaging MIT); Moonshine streaming models are MIT;
Parakeet TDT 0.6B v2 is CC-BY-4.0 (NVIDIA; ONNX export by istupakov); Silero VAD is MIT.

The embedded Inter and Oxanium fonts (SIL Open Font License) and Lucide icons (ISC) have their
licences in `assets/fonts/`. The logo (`assets/logo/`) is the Event Engineering four-square mark with
its bottom row turned into two caption lines and one square dimmed: the subordinate.
`assets/logo/make_logo.py` regenerates it.
