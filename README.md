# Subordinate

Offline live captions for events. Subordinate turns speech into captions in real time and shows them
full screen on a second display, over a key colour for the vision mixer. It runs on the computer's
CPU: no cloud, no subscription.

[![Build](https://github.com/Event-Engineering/Subordinate/actions/workflows/build.yml/badge.svg)](https://github.com/Event-Engineering/Subordinate/actions/workflows/build.yml)

![Subordinate captioning: the output preview with live captions, the transcript, and the caption text settings](docs/screenshot.png)

## Install

Download from [Releases](https://github.com/Event-Engineering/Subordinate/releases/latest):

- **Windows 10/11 (64-bit):** `…-setup.exe`, or the portable `.zip`
- **macOS 13.4+ (Apple Silicon):** `.dmg`; drag to Applications, then right-click → Open the first time

On first launch the app offers to download its speech models (about 1.4 GB, once). After that it
works offline. It offers new versions under Settings → App → Updates; nothing installs by itself.

## Use

Choose the audio input (Settings → Input) and the output display (Settings → Output), then press
**Start Captioning**. Settings apply live.

| Key | |
|---|---|
| F5 / Ctrl+1 | Start, or stop (hold, or press twice) |
| F6 / Ctrl+2 | Hide / show captions |
| F7 / Ctrl+3 | Freeze |
| F8 / Ctrl+4 | Clear |
| F9 / Ctrl+5 | Test pattern |

On a Mac, use ⌘ instead of Ctrl.

## Remote control

- **[Bitfocus Companion](https://bitfocus.io/companion):** Settings → App → Save Companion Module,
  import it in Companion, and add the Subordinate connection (it finds Subordinate on the network).
  Then drag the ready-made buttons from Presets.
- **OSC** on UDP port 9000: see [docs/osc.md](docs/osc.md).

## More

- [Show-day checklist](docs/show-day.md)
- [Configuration, engines and performance](docs/configuration.md)
- [Building from source](docs/building.md)

## Licence

MIT: see [LICENSE](LICENSE). The speech models are downloaded separately under their own licences:
Nemotron (NVIDIA Open Model License), Parakeet (CC-BY-4.0), Moonshine and Silero VAD (MIT).
