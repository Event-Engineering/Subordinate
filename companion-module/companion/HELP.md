## Subordinate

Controls [Subordinate](https://github.com/Event-Engineering/Subordinate), the offline live captioning app, and shows what it is doing.

### Setup

1. Start Subordinate on the captioning computer. Remote control is on by default (Settings → App).
2. Add this connection. Pick Subordinate from the list if it appears, or choose **Manual** and enter the IP address and port shown in Subordinate under **Settings → App → Companion**.
3. Open the **Presets** tab and drag the buttons onto a page.

Nothing needs setting in Subordinate: the connection subscribes itself, and Subordinate shows it as connected.

### Presets

| Button | Press | Hold 1 s |
| --- | --- | --- |
| Start captioning | Start | Stop (when captioning) |
| Hide / show captions | Fade out or back in | |
| Freeze | Hold the captions on screen | |
| Clear | Clear the captions now | |
| Test pattern | Take it off | Put it on |

Stopping and the test pattern need a hold, so a stray press can't take captions off air.

Status buttons: **Status** (state and latency), **Latency** (amber above 1 s, red above 2 s), and alarms for **No audio**, **Engine behind** and **Offline**. **Last caption line** is useful as a confidence monitor.

### Actions

Captioning, Captions (show/hide), Freeze and Test pattern each take **Toggle**, **On** or **Off**. Clear has no options.

### Feedbacks

Captioning, Captions visible, Captions frozen, Test pattern, No audio, Engine falling behind, Connected, and Latency above (with a threshold). Invert Captions visible for "hidden", and Connected for an offline alarm.

### Variables

`connected`, `captioning`, `captions_visible`, `frozen`, `test_pattern`, `no_audio`, `falling_behind`, `latency_ms`, `latency` (text), `state` (Offline, Stopped, Captioning, Hidden, Frozen, Test pattern), `engine`, `engine_status`, `last_line`, `uptime`, `version`.

### Network

UDP, to the port Subordinate listens on (9000 by default). Subordinate replies to the port this connection sends from, so no ports need opening on the Companion machine. If the list stays empty, Bonjour is probably blocked on your network: use Manual.
