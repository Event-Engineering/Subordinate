# OSC

Subordinate listens on UDP port 9000 (Settings → App → Other OSC software). The `/subordinate`
prefix is optional. With no argument a command toggles; `1` or `0` sets it.

| Address | |
|---|---|
| `/captioning [1\|0]` (`/start`, `/stop`) | Start or stop captioning |
| `/captions [1\|0]` (`/show`, `/hide`) | Fade captions in or out |
| `/freeze [1\|0]` | Hold the captions |
| `/testpattern [1\|0]` | Test pattern |
| `/clear` | Clear the captions |
| `/status` | Reply once with the full state |
| `/subscribe [port] [name]` | Send state changes to the sender for 60 s; renew to stay subscribed |
| `/unsubscribe [port]` | Stop sending |

State arrives as `/subordinate/state/<name>` with one argument: `captioning`, `captions`, `freeze`,
`testpattern`, `noaudio`, `behind` (0/1), `latency` (ms), and `engine`, `status`, `line`, `uptime`,
`version` (text). Changes are sent within 250 ms and the full state every 5 s.

For software that can't subscribe, set a fixed **Feedback to** address. Subordinate is advertised
over Bonjour as `_subordinate._udp`.
