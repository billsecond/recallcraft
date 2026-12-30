# Roadmap

## M0 — the first version (0.1, this one)

- [x] The recording: microphone and computer sound, Opus in five-minute files, silence left out,
      kept 48 hours (a setting), read while it's written
- [x] The computer's sound from the speaker's loopback (as ScreenGrabCraft): the default speaker,
      or the one a call plays on; RecallCraft's own playback kept out of the transcript
- [x] Calls found by which program holds a microphone open (WASAPI audio sessions), webviews put
      down to their app; the meeting's title from its window; browser meetings named by service
- [x] The call's microphone followed during a call; a Bluetooth headset's only during calls
- [x] Live transcript: utterances cut at pauses, packed into Whisper windows, heard in a worker
      program; what was said just before a call was noticed is heard too
- [x] You and the others by stream; the others told apart by voice (cepstra and pitch,
      Bhattacharyya distance), named voices known again on later calls
- [x] Echo: the speakers heard by the microphone left out, by loudness and by words
- [x] Tray: Replay, Pause, Settings, status; Replay shortcut; a dot during calls
- [x] Replay stops when it has played the last seconds, with a bar that shows it and a Stop;
      what RecallCraft plays isn't recorded
- [x] Window: calls by day, live call, transcript following playback, speed 0.75–2× (pitch kept),
      activity strip, catch up, stop, rename, keep, delete, copy, search, last 48 hours by minute
- [x] Export: WAV mixed/stereo/separate, Opus; text, Markdown, SRT, WebVTT, JSON
- [x] Sign-in service with a supervisor; one instance; logs; CLI
- [x] Updates: GitHub's latest release checked now and then (never during a call); on Windows the
      MSI or portable zip downloaded, checked against the release's checksums and installed on
      Update now, from a notice, the tray or Settings

## M6 — looking back on a call

- [x] Who said what, line by line: from who the app showed speaking, how each line sounds, and the
      owner's word, worked out again as more is known; unsure lines stay unnamed
- [x] Putting a name right for the whole call or for one line
- [x] A call in short (summary, tasks, decisions, open questions, topics) by a language model on
      this computer, each thing with its moment; who spoke when
- [x] A chat beside the calls: about the one shown, the one going on, a time frame or all of them,
      with questions that follow on; tasks from every call
- [ ] The chat in a small window of its own, to keep over the meeting
- [ ] The summary in an export
- [ ] Summaries of every earlier call in one go

## M1 — next

- [ ] An installer (MSI, per user), with the model beside the program; a Start menu entry
- [x] Names from the meeting app itself (first version): the participants, who it shows speaking
      and the live captions' speakers through UI Automation, matched to the voices by time; to
      be tuned against real Teams, Zoom and Meet calls (`recallcraft-cli call-window`)
- [x] Names from the meeting app, second pass: "Last, First" names kept whole, names on pictures
      and doubled caption authors read right, the app's names put right as more of the call is
      seen (the owner's never), a one-to-one call's other person named, and the people the app
      showed offered when naming a voice
- [x] A waveform to zoom into (scroll to zoom, drag to move, click to play from that moment),
      the sound itself when zoomed in; on a call and on everything heard; Stop on every page
- [ ] The meeting app's names tuned on real calls: each app's own words for speaking, its
      captions' layout, and languages other than English
- [ ] Encryption at rest (Windows' data protection for the user), keys per file
- [ ] A storage limit as well as a time limit
- [ ] Transcribe any stretch of the last two days on request (not only calls)
- [x] A larger speech model to choose (Small, Medium), downloaded when chosen and checked
- [ ] Re-hear a call with a larger model when the computer is idle
- [ ] The graphics card for the speech model (the larger ones would be much quicker)
- [ ] Mark a moment during a call (a shortcut), shown in its transcript
- [ ] Edit a line of the transcript

## Later

- [ ] macOS: the computer's sound (ScreenCaptureKit audio), calls by the microphone in use
- [ ] Linux: the computer's sound (PipeWire monitor), calls by the microphone in use
- [ ] Other languages (the multilingual Whisper models need the language told)
