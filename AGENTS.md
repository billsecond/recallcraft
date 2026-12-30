# RecallCraft — instructions for agents

RecallCraft is an open-source, Rust-native recall utility: a tray service that keeps the last
hours of the microphone and the computer's sound, finds calls on its own, and writes them down as
they happen, with a window to browse, replay and export them. It follows the conventions of its
sibling `../ScreenGrabCraft` (read its `CLAUDE.md`); the speech engine and much of the desktop
code come from there.

## Start every session here
1. Read `plan/STATUS.md` if it exists (`plan/` is gitignored), else `ROADMAP.md`.
2. Don't stop to ask unless a decision is genuinely the owner's (licensing, publishing, pushing to
   new remotes, secrets, anything that records or plays sound on the owner's computer beyond a
   short test they know about).

## Never crash
It runs all the time; a crash loses what was being said.
- **No panics in non-test code:** no `unwrap()`, `expect()`, `panic!`, `unreachable!`, `todo!`,
  `unimplemented!`; no `unsafe` (`unsafe_code = "forbid"`). Crate roots carry the `deny` list.
- **Everything from outside is hostile:** the recording's files, call files, settings, WAV files,
  devices' answers, the worker's answers. `get()` instead of `[i]`, checked arithmetic, capped
  sizes and loops. Codecs and the speech model run under `catch_unwind`.
- Every crash fix lands with a regression test.

## Recordings are private
- **Two network features, both the owner asked for:** the update check
  (`crates/desktop/src/update.rs`, the service's side in `apps/recallcraft/src/update.rs`):
  GitHub's latest release, nothing about the owner sent, never during a call, off in Settings;
  and a larger speech model, downloaded only when the owner chooses Small or Medium
  (`crates/desktop/src/models.rs`, `apps/recallcraft/src/speech_model.rs`) from the repository's
  `speech-models` release, checked against the SHA-256 in the code. No telemetry, nothing else.
  Adding another network feature is the owner's decision.
- **Summaries and answers stay on this computer:** `crates/assist` sends transcripts to Ollama at
  `127.0.0.1` and nowhere else. No other host, no proxy, no redirect, and no model that Ollama
  runs elsewhere; keep it so.
- Nothing of what was said is logged (times, sizes, device and program names only).
- **Never record or play sound on the owner's computer without saying so first**, and never commit
  a recording. Tests use made-up sound; `crates/engine/examples/simulate.rs` plays a call made
  with Windows' text-to-speech voices through the real recorder and hearer, without devices.

## Architecture (see `docs/architecture.md`)
| Layer | Crate | Job |
|---|---|---|
| L1 | `model` | settings, calls, lines, speakers, times |
| L2 | `store` | the recording (Opus in five-minute files), calls, retention, export, WAV/Ogg |
| L2 | `speech` | Whisper (ScreenGrabCraft's), utterances, echo, packing, voices |
| L3 | `audio` | capture (WASAPI / cpal), placing blocks in time, playback, time-stretch |
| L3 | `calls` | calling apps, the call detector, window titles, probing Windows |
| L3 | `assist` | a call in short and answers, by a language model in Ollama on this computer |
| L4 | `engine` | the recorder, the devices loop, the hearer and its worker, who said what, the assistant |
| L5 | `desktop` | paths, settings file, log, one instance, sign-in, supervisor, icon |
| apps | `recallcraft`, `recallcraft-cli` | the service + window + worker, and the CLI |

- Nothing below `apps/` depends on eframe/egui/winit/tray-icon/global-hotkey/rfd (`cargo xtask layers`).
- The service starts the window (`--window`) and the hearing worker (`--hear`) as its own child
  processes. The computer's sound is a speaker's loopback (as ScreenGrabCraft's), so RecallCraft's
  own playback is in it: the service is told when it plays (`--own-sound`, `--own-sound-stopped`),
  and the recorder writes that stretch of the computer's sound as silence (and the hearer leaves
  it out of the transcript). Playback always has an end, so a replay can't feed itself.
- The window only reads what the service writes, plus the settings, owner edits to a call, and the
  summaries and answers the owner asks for. Edits go through `CallStore::update` and `who`.
- Who said a line is `Call::line_name` on a call opened with `engine::who::open`, not the voice's
  name: a voice can be two people's. A line that can't be told stays unnamed; never guess.

## Assets
Every asset is original (drawn in code, like the icon: `crates/desktop/src/icon.rs`), public domain,
or under a licence that allows redistribution, and **every asset file has a row in
[`ATTRIBUTION.md`](ATTRIBUTION.md)** (author, source, licence); `cargo xtask assets` fails otherwise.
`cargo xtask icon` writes the icon's files for the packages (`assets/app-icon/`).

## No product names
Never name the commercial meeting recorders and notetakers RecallCraft is modelled on, or their
makers, anywhere in the repository (code, comments, tests, strings, docs, file names), nor in
commit messages and pull requests: say what a feature does instead. `cargo xtask names` fails if
one appears; it keeps only the words' hashes, and `cargo xtask names hash <word>` prints the line
to add for another. The calling apps RecallCraft finds calls in (Teams, Zoom, Slack, Webex,
Discord, WhatsApp, …) are named on purpose and are never on that list.

## Quality gates
Before every commit: `cargo xtask ci` (fmt, clippy -D warnings, tests, assets, names, layers).
Commit after every arc of work that builds, with a task id (`M1.2: …`).

## Releasing
`docs/releasing.md`: `cargo xtask version set X.Y.Z`, tag `vX.Y.Z`, and `.github/workflows/release.yml`
builds every package with `packaging/` (each one carries the speech model where the programs look
for it) and publishes one release.

## Running
- `cargo run --release -p recallcraft` (the service and the window); `RECALLCRAFT_NO_PREFS=1`
  runs with temporary settings and data, no sign-in entry and no instance lock.
- Logs: `%APPDATA%\RecallCraft\logs\service.log`, `window.log`, `hearer.log`, `supervisor.log`.
- `cargo run -p recallcraft-calls --example probe` shows which programs have a microphone open.
- `cargo run -p recallcraft-audio --example devices` lists microphones and checks each source for
  three seconds (prints loudness only).
- `cargo run --release -p recallcraft-speech --example voices -- a.wav b.wav` shows how far apart
  voices are.
