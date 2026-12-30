## RecallCraft 0.7

The last two days of what you heard and said, every call written down as it happens, and now what each one came to, all on your own computer.

**New in 0.7**

- **Each call in short.** Once a call has ended, RecallCraft writes what it was about, your tasks and everyone else's, what was decided, what was left open, and the topics in turn. Each has the moment it's from: click it to go there. **Who spoke** shows each person's part along the call, and **Tasks from your calls** lists what you said you'd do on any of them, to tick off. For a call from before the update, open it and choose **Summarize this call**.
- **Chat.** Ask about the call you've opened, the call going on now ("What did I miss in the last ten minutes?"), a time frame (today, this week, or from one time to another) or all your calls. Ask on from an answer ("Who said that?"). Answers link to the moments they're from. A language model can miss things and get things wrong, most of all across many calls, so look at the moment when it matters.
- **Both need Ollama, and stay on your computer.** Summaries and answers are written by a language model in [Ollama](https://ollama.com), which you install yourself, with a model of your choosing. RecallCraft only ever talks to it on this computer, and never uses a model that Ollama runs elsewhere. Without Ollama, everything else works as before.
- **Names line by line.** Each line of a transcript now gets its own name, from who the meeting app showed speaking and how the line sounds; before, a whole voice got one name, right or wrong. A line that can't be told stays *Speaker 2* rather than get a guessed name, so some calls show fewer names than before, and names on calls you already have may change. Turning on the app's live captions helps most.
- **Put one line right.** Click a name to change it everywhere on the call, or right-click a line to change just that one. Your word is never replaced.
**New in 0.6.4**

- **The one person unmuted is the one talking.** Teams doesn't show who's talking, but it does show who's muted. When everyone else on the call is muted but one person, what's heard from the others' side just then is theirs, and that voice is named after them. That suits a stand-up, where people unmute to speak.
- **You're you when you run the meeting.** When you control the meeting, Teams describes your own video differently, and 0.6.3 missed it.
- **Calls are titled after the meeting again.** Teams now puts your account in the meeting window's title too, and RecallCraft had dropped every such title, so calls were all "Microsoft Teams call". They have the meeting's name again, or the other person's name on a one-to-one call.

**New in 0.6.3**

- **Teams' live captions name who said what.** Turn on **Captions** in the Teams call's bar, and RecallCraft takes the speaker of each new caption as who's talking, so the voices on a group call are named after them. 0.6 took the captions' own buttons (their height, settings and feedback) for people and could miss a line.

**New in 0.6.2**

- **As many speakers as there are people.** One person's voice is often heard as several, so a call with two others could show *Speaker 1* to *Speaker 5*. When the meeting app shows who's on the call, RecallCraft now never keeps more voices than that: the closest-sounding are made one, with their lines (and a name, if one had it). Voices you named differently are never made one. Teams doesn't show who's talking, so on a group call you name each voice once, with the buttons for the people Teams showed.

**New in 0.6.1**

- **Your own video isn't someone else.** Teams calls your own video "Myself video, *your name*"; 0.6 took that for another person on the call, so on a one-to-one call the other side's voices stayed *Them* and *Speaker 2*. Now it's known as you, and the other person's name goes on their side of the transcript.

**New in 0.6**

- **A waveform to look into before you listen.** A call's page and Everything have a waveform of the sound: you above, the others below, a ruler of time, and the transcript's lines (or the calls) under it. Scroll on it to zoom in and out, drag to move along, and click exactly where you want to listen from; hover to see what was said there. Zoomed in to a few seconds it shows the sound itself. While it plays, it follows along. The strip above it and the minute grid on Everything now take the waveform there instead of playing from the start of the block (double-click a minute to play it straight away).
- **Stop, wherever you are.** While something plays, a bar at the bottom of the window has Pause and Stop, on every page. Space plays and pauses.
- **Better names from Teams.** Names shown as "Doe, Jane" are kept whole (and yours is known as you), names on pictures are read, and captions keep each line with the right person. A name the meeting app gave early is put right as more of the call is seen (yours never is), the other person on a one-to-one call names their side, and naming a voice offers the people the app showed, one click each.
- **Update notices that don't vanish.** A notice that took another's place (Installing…, or the answer to Check for Updates) could disappear before it was seen; it's shown now.

**New in 0.5**

- **A larger speech model, if you want one.** Settings › Calls › Speech model: **Base** (installed, the quickest), **Small** (hears better; a 270 MB download, about three times the work) or **Medium** (hears best; an 830 MB download, about ten times the work, for a fast processor). The one you choose is downloaded once from RecallCraft's page on GitHub and checked; Base hears until it's there, and it takes over between calls. Choosing another deletes it.

**New in 0.4.1**

- **Replay stops, and isn't recorded again.** Replay plays the last 30 seconds (or what Settings › Replay says) and stops when it has played them. A bar at the bottom of the screen shows how far it has got, with a **Stop**; the shortcut again, or the tray's Stop Replay, stops it too. What RecallCraft plays isn't recorded, so a replay no longer turns up in the next one, round and round. In the window, Catch up stops once it has caught up, and Stop is next to Play.

**New in 0.4**

- **Names from the meeting app.** During a call, RecallCraft reads the meeting app's window the way a screen reader does. It sees who's on the call, who the app shows speaking, and who said each line in the app's live captions. A voice whose lines keep coming while the app shows the same person speaking is named after them, so *Speaker 2* becomes *Jane Doe*. A name you gave is never replaced. The call's page lists who the app showed in the meeting, and search finds calls by those names. Turning on the app's live captions helps. Turn it off in Settings › Calls.
- **`recallcraft-cli call-window`**, run during a call, shows what the meeting app's window tells RecallCraft. It's for when names don't appear.

**Coming from 0.3, 0.4, 0.5 or 0.6:** RecallCraft offers this update by itself (or choose Check for Updates… in the tray). **Coming from 0.2:** 0.2 can't update itself, so install 0.7 over it once (the MSI upgrades it in place; for the portable zip, unzip over the old folder). From then on, updates come to you.

**New in 0.3**

- **The other side of every call.** RecallCraft now records what your speakers or headset play the way ScreenGrabCraft does: from the speaker itself (the default one, or the one the call plays on). The other people on a Teams, Zoom or Slack call are heard and written down; 0.2 could miss them. RecallCraft's own replays are kept out of the transcript.
- **Updates, without the hunting.** RecallCraft checks for a new version a minute after it starts and every six hours, never during a call. On Windows it downloads the update and checks it against the release's checksums, then offers it in a small notice, the tray menu and Settings › Updates. **Update now** installs it and RecallCraft starts again. This works for the installer and the portable zip. Pressed during a call, it waits for the call to end. Turn the checks off in Settings › Updates.
- **Every system, for real.** 0.2's release had only the Windows x64 files. This one has the installers and packages for Windows (x64, x86, ARM64), macOS, Linux and FreeBSD.

**New in 0.2**

- **Calls named after who they're with.** A call's title comes from the call's own window, never from your account (your email, your organisation's domain), and a one-to-one call's title names the other person, who labels their side of the transcript.
- **Stays in the tray until you quit.** Closing or minimising the window puts it in the tray; RecallCraft keeps recording until you choose Quit, in the tray's menu or in Settings. It's started again if it ever stops unexpectedly.
- **Record all the time, or only during calls**, in Settings or the tray's menu.

**What it does**

- **Always recording, compactly.** Your microphone and what the computer plays, as Opus in five-minute files; silence isn't kept. Older than the setting (48 hours by default) is deleted, except the calls you keep.
- **Knows when you're on a call** in Teams, Zoom, Slack, Webex, Discord, WhatsApp, Phone Link, a browser meeting or another calling app, and names it from the meeting's window.
- **Live transcript.** Whisper runs on your computer, in a program of its own at below-normal priority, only on what's said during calls; the others are told apart by their voices.
- **Replay** the last 30 seconds at 1.5× (Ctrl+Alt+R), **browse** the calls by day, **search** what was said, and **export** the sound (WAV, stereo WAV, Opus) and the transcript (text, Markdown, SubRip, WebVTT, JSON).

**Early alpha.** The foundations are in place and tested; see the [README](https://github.com/GITHUB_REPOSITORY#readme) and the roadmap for what's next. **In many places everyone on a call must agree to it being recorded: that is yours to arrange.** Nothing you record leaves your computer: there's no account, no cloud, no telemetry. The only network requests are the update check, which asks GitHub for the latest release and sends nothing about you (turn it off in Settings › Updates), and a larger speech model if you choose one. Summaries and answers are asked of Ollama on this computer, never over the network.

RecallCraft for Windows, macOS, Linux and FreeBSD. Every file is listed with its SHA-256 in `SHA256SUMS.txt`. **Windows is where RecallCraft records both sides of a call and finds calls on its own;** on macOS, Linux and FreeBSD it records the microphone, and the rest isn't done there yet.

RecallCraft is two programs: `recallcraft`, which lives in the system tray (the menu bar on macOS), records, and opens the window where the calls are listed; and the command-line program `recallcraft-cli`, for scripts and agents (the calls, their transcripts, exports and search). The speech model (OpenAI's Whisper base.en, MIT) is in every package.

| Platform | File | |
|---|---|---|
| Windows 10 (2004) / 11 (x64, x86, ARM64) | `recallcraft-<ver>-windows-<arch>.msi` | Installer, just for you (no administrator: `%LocalAppData%\Programs\RecallCraft`; on the command line `msiexec /i <msi> ALLUSERS=2 MSIINSTALLPERUSER=1`) or for everyone on this PC (Program Files\RecallCraft, the default), with a Start menu entry. RecallCraft starts at every sign-in for the person who installed it (and right away from the finish page), and for anyone else on the PC once they've started it themselves; turn that off in its settings or in Task Manager › Startup apps. Upgrading or uninstalling closes the running RecallCraft. `recallcraft-cli.exe` is installed next to it. |
| | `recallcraft-<ver>-windows-<arch>-portable.zip` | Portable: unzip anywhere and run `recallcraft.exe`; includes `recallcraft-cli.exe` and the model. Its first start arranges to start at sign-in (turn it off in its settings). |
| macOS 11+ (Apple silicon and Intel) | `recallcraft-<ver>-macos-universal.dmg` | Drag RecallCraft to Applications. It runs in the menu bar (no Dock icon), asks once for the microphone, and starts itself at sign-in. |
| | `recallcraft-cli-<ver>-macos-universal.zip` | The command-line program alone, with the model. |
| Linux x86_64 and aarch64 (glibc 2.35+) | `recallcraft-<ver>-linux-<arch>.AppImage` | `chmod +x` and run (if it does not start, add `--appimage-extract-and-run`); the CLI is inside too. The `.zsync` next to it enables delta updates. |
| | `recallcraft-<ver>-linux-<arch>.deb` / `.rpm` | `sudo apt install ./recallcraft-*.deb` or `sudo dnf install ./recallcraft-*.rpm`. RecallCraft arranges to start at sign-in, for you, the first time you run it (`~/.config/autostart`); a systemd user unit, `recallcraft.service`, is there as the alternative. |
| | `recallcraft-<ver>-linux-<arch>.flatpak` | `flatpak install --user recallcraft-*.flatpak` (the freedesktop runtime comes from Flathub). It doesn't start at sign-in yet. |
| | `recallcraft-<ver>-linux-<arch>.tar.gz` | `bin/` with both programs; the desktop entry, metainfo, icons, the model and an autostart entry under `share/`; the systemd user unit under `lib/`. |
| FreeBSD 15 (x86_64) | `recallcraft-<ver>-freebsd-x86_64.tar.gz` | Both programs, the desktop entry, the icons, the model and an autostart entry. |

On Linux and FreeBSD the tray icon uses the StatusNotifierItem protocol: KDE Plasma, Xfce, Cinnamon and MATE show it; GNOME needs the AppIndicator extension.

The builds are not signed with a publisher certificate yet: Windows SmartScreen and macOS Gatekeeper will ask before running them.
