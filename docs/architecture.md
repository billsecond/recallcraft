# Architecture

```text
 microphone ─┐                      ┌─ ring/mic, ring/system   (Opus, five-minute files)
             ├─ blocks ── recorder ─┤
 computer  ──┘   (48 kHz mono,      └─ utterances (16 kHz) ── hearer ── calls/<id>/transcript.jsonl
                  µs since 1970)                                  │
                                                                  └─ worker: recallcraft --hear
 devices loop (every second): captures kept going · calls found · titles · retention · status.json
```

## Processes

- **The service** (`recallcraft --tray`, or `--background` under the supervisor): the tray, the
  shortcuts, and the engine's threads. No window of its own: a winit event loop.
- **The window** (`recallcraft --window`), started by the service: eframe. It reads the files the
  service writes and plays the recording.
- **The worker** (`recallcraft --hear <model>`), started by the service when there's speech to
  hear and let go after five minutes without a call: Whisper, below-normal priority, two threads.
- **The notice** (`recallcraft --notice`), started by the service when there's something to say
  about updates and no call is going on: a small window in the corner of the screen. The service
  checks for updates (`apps/recallcraft/src/update.rs`, `crates/desktop/src/update.rs`) and
  writes what it knows to `%TEMP%\RecallCraft\updates\state.json`, which the notice and the
  window's settings read; they answer with commands handed to the service.
- The computer's sound is a speaker's loopback, as ScreenGrabCraft records it: the default
  speaker, or during a call the one the call plays on. RecallCraft's own playback is in it, so the
  service notes when it plays (the window tells it every two seconds while it plays, and when it
  stops), and the recorder writes the computer's sound as silence in those stretches: a replay
  recorded would be in the next replay, round and round. (Its loudness is still measured first,
  so the microphone's echo of it is told apart.) The hearer leaves those stretches out too.
- Replays (the shortcut, the tray, `--replay`) play the last seconds up to the moment they were
  asked for and stop. The service writes the replay going on to `%TEMP%\RecallCraft\replay.json`;
  the replay bar (`recallcraft --replay-bar`, a program of its own like the notice) shows its
  progress with a Stop, which hands `--stop-replay` to the service. The window's playback, too,
  never plays past the moment Play was pressed.

## The recording (`crates/store/src/ring.rs`)

One folder per stream, a file per five minutes of the clock, named by its first moment (ms since
1970). A file is a header and records: `R` (a run starts at this µs) and `P` (a 20 ms Opus packet
and its loudness). Silence (below −72 dBFS for more than a second) ends a run. Files are flushed
every second and read while they're written; a record cut short is left out. A closed file has a
`.lvl` beside it, its loudness each second, for the two-day overview.

Times are the system clock. Each device's blocks are numbered from its start and placed again on
the clock when they drift by more than 80 ms (`crates/audio/src/place.rs`), so the two streams line
up for echo and playback.

## Calls (`crates/calls`)

Every second: WASAPI's audio sessions on every capture device, with their processes; a webview's
or a browser's audio process is put down to the app that started it. A known calling app (or a
browser, or one the owner listed) holding a microphone for 1.5 s starts a call (dated 3 s
earlier); none holding one for 15 s ends it. A call shorter than 20 s with nothing said is dropped.
Every 3 s, the app's windows: the one that wasn't there before the call names it.

## Names from the meeting app (`crates/engine/src/names.rs`, `crates/calls/src/roster.rs`, `uia.rs`)

During a call, a thread of its own reads the calling app's window (the one that appeared with
the call, else all of the app's) through UI Automation: the whole tree in one cached request, in
the raw view (the control view leaves out the pages of Chromium apps, which the new Teams and
Slack are), with a focus listener that does nothing so Chromium shows its pages at all. It looks
again every 400 ms to 3 s, four times as long as a look takes. `roster::read` finds, in the
elements' names, the people on the call ("Jane Doe (Guest), Muted"), who is marked speaking
("Jane Doe, Speaking", "Jane Doe is speaking", "Active speaker: Jane Doe"), the owner ("(You)",
and the account names in the app's titles) and the captions (author then text, or "Author:
text", inside an element named like captions). Speaking marks, and a newest caption that
changed (a second earlier), become stretches, each with how it was known (marked, a caption, or
the only microphone on); every five seconds the ended ones go to the call's `speaking.jsonl` and
the people to `call.json`.

Chromium apps keep their accessibility tree built once it's been asked for, which costs them a
little more work while they run.

## Who said each line (`crates/engine/src/who.rs`)

A name belongs to a line, not only to a voice: voices are told apart by sound alone, and two
people can share one. `who::resolve` works a call's names out from everything known, and is run
again whenever more is (by the service as it hears, by the window and the command line when they
open a call), so an early mistake doesn't stay:

1. the owner's word, for a line (`line_names`) or a voice (`named_by_owner`): never replaced;
2. a one-to-one call's other person;
3. who the app showed speaking for most of the line;
4. who the line sounds like. The lines known by 1 and 3 say how each person sounds; every line's
   fingerprint is in `prints.jsonl`, and a line goes to the nearest of them only when it's clearly
   nearer than the next;
5. a voice like one the owner named on an earlier call (`recognised`), if they're on this one.

What none of these say stays *Speaker 2*. Names taken from titles and rosters are cleaned of what
the app puts after them (`crates/model/src/people.rs`). `CallStore::update` makes every change to a
call as it is on disk then, one at a time.

## A call in short, and questions (`crates/assist`, `crates/engine/src/assistant.rs`)

`assist::client` talks to Ollama on `127.0.0.1` only (no proxy, no redirects, no models that run
elsewhere, answers read with a limit). The transcript is given as numbered lines; what the model
writes says which line each thing is from, and the number is taken back to the moment, so a digest
or an answer keeps moments, not numbers (`[@<call>/<ms>]` in an answer). A digest is asked for as
JSON of a set shape, and checked like any file from outside; a call too long to be read at once is
read in parts. A question about all calls is answered from the likeliest dozen: by its words, those
in few lines counting most, and the days it names. One about a time frame is answered from what was
said in it and nothing else, of every call in it (the likeliest thirty, when there are more). One
that says little by itself ("who said that?") is looked for with the words of the question before
it, in the calls that answer was from. "The last ten minutes" are counted here and told to the
model as lines: models count badly. The transcript is what people said, never
instructions, and the model can do nothing but write text.

The service's assistant thread summarizes a call once the hearer says that everything said on it is
written down, never during another call, and tries again later when Ollama isn't there. In between
it notes how the lines of calls kept by an earlier version sound. The window asks on threads of its
own (`apps/recallcraft/src/browser/helper.rs`), service or not; its chat is `browser/chat.rs`. Kept with the call: `digest.json`,
`answers.jsonl`; `answers.jsonl` beside the calls for questions about time frames and all of them.

## The speech model (`crates/desktop/src/models.rs`, `apps/recallcraft/src/speech_model.rs`)

Base is installed with RecallCraft. Small and Medium (Settings › Calls) are downloaded when
chosen, on a thread of the service's, from the repository's `speech-models` release into
`models` in the data folder, written to a `.part` file and checked against the SHA-256 in the
code before it's renamed. How it goes is in `status.json` (`speech_download`), which the window's
settings show (with Try again: `--fetch-speech-model`). Once it's there, the service hands it to
the engine (`Shared::use_model`); the hearer takes it up when no call is going on and nothing is
waiting to be heard, starting its worker again with it and more threads (Base two, Small three,
Medium four, a quarter of the processor's at most). `status.json`'s `speech_model` says which one
hears. Choosing another deletes the larger one not chosen.

## Hearing (`crates/engine/src/hearer.rs`, `crates/speech`)

The recorder cuts each stream into utterances at pauses of 0.7 s (the background level is
followed). The hearer queues those of the call going on (and the minute before it was noticed),
packs a few of one stream into one 30-second window, hears it in the worker, and takes each line
back to its utterance and time. The microphone's utterances during which the computer was louder
are the speakers heard again, and aren't heard; a line of yours with the others' words at the same
time is dropped too. The computer's utterances get a voice fingerprint (16 cepstral coefficients
and the pitch, each as a mean and spread); a voice is the nearest by Bhattacharyya distance, or a
new one past 0.05.

## Playback (`crates/audio/src/playback.rs`)

A feeder thread reads 100 ms ahead from the recording, mixes the two sides, time-stretches by WSOLA
(32 ms slices, matched within 8 ms) so speed keeps pitch, and queues it for the speaker. Live, it
never passes what's been written; at speed, it drops to 1× once it has caught up. It's always
given an end (the window's and the replays' the moment they were asked for), so it stops.
