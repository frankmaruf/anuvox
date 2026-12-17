# Anuvox M2: Desktop player, progress

**State 2026-12-18:** the player's core is done, and Anuvox's own window plays films with the approved design. The owner has not watched anything with it yet. Started before the Windows result was in, see requirements 8.3. M2 itself passes only after a week of real use.

## The window (`crates/anuvox-app`)

Three threads: the window draws, the player does everything else, mpv runs by itself. The window sends commands and shows the state, both from the control interface.

| Measured on the owner's computer, invisible screen at scale 1.5 | 720p film | 4K HEVC | Wanted |
| --- | --- | --- | --- |
| First picture after the start of the program | 0.5 to 0.7 s | 0.5 to 0.6 s | 1.5 s |
| Pictures lost in 30 s, with a seek, controls hidden | 0 | 0 | as mpv alone (0) |
| The same with a menu open and the glass following the film | 0 | 0 | as mpv alone (0) |
| Processor with a menu open | about 25 % of one core | about 24 % | only while controls are visible |
| Exact seek | 60 to 90 ms | **210 to 270 ms** | 150 ms |
| Processor while playing, controls hidden (mpv alone) | 13.8 % of one core (14.5 %) | 10.7 % (11.4 %) | as mpv alone |
| Processor while paused | 1.2 % | 1.5 % | near zero |
| Processor on the start screen | under 1 % | | near zero |

A tour clicks through 59 steps (buttons, seek bar, all menus, chapters, queue, typing and pasting a name, saving and copying a picture, glass over a dark and a bright scene, full screen, small window, all settings) and checks each. Checked besides: hard kill, ending by signal and by command, the request to keep the screen on is made and withdrawn. Found and fixed on the way: controls vanished under a resting pointer so that the next click paused the film, `q` on the start screen closed the program instead of being typed, pasted nonsense ended the running film, keys were dead or went to the wrong place after leaving a text field, "forget everything" remembered the open film again, and two parts of the program creating the database at the first start got in each other's way. **Until 2026-12-18 the glass showed a frozen picture**: Slint keeps rounded areas until a property changes. It follows the film now; the figures for glass above are new.

**All of this used made-up clicks and keys on an invisible screen.** Not tried yet: a real keyboard and mouse, the file dialog, and whether the owner's desktop really keeps the screen on. The window builds for Windows but has not run there.

**Works:** film, start screen with the last films and their pictures, play and seek, volume and output, sound tracks and dubs, level of the original under the dub, subtitles with delay and size, speed, queue with shuffle, repeat and dragging, full screen, saving and copying a picture, a list of chapters, picture facts, messages and short answers to keys.

**Differs from the mockups on purpose:** transcript, assistant and TV have no buttons until they exist (M3, M5, M6). Previous and next appear when there is a queue. Without a dub there is no dub button.

**Settings page:** eight sections, search, and every change saved at once. It changes single lines of `config.toml`; comments and everything else stay, and a file with a mistake is never overwritten. A mistake there no longer keeps the window from opening. Changes reach the running film. Every shortcut can be changed; a key that had another use says so. The sliders and sizes in the film's own menus are the same settings.

It differs from mockup 7: only settings that do something are there. Voice for every speaker, the film's own subtitles, waiting for the dub, the choice of the Claude profile and voice samples come with M3; assistant, appearance and backup with M5 and M6.

**Dropping files** works on Wayland with code of our own, because neither Slint nor winit reports it there. KDE tells only the first listener of a program, and that was Slint's clipboard, so a small change in a copy of that library lets ours register first (`vendor/README.md`). Tested with real drags by a simulated mouse on the invisible screen: a film, subtitles onto a running film, a film together with its subtitles, two films, a name as text, and something unusable. Only KDE was tried. Windows and X11 use winit's own reports, **not tried yet**.

**Missing in the window:** use by touch.

## Structure

One controller talks to mpv. Everything else sends it commands and reads its state, both plain data that can be written as JSON (FR-FUT-004). The window, the command line and the keys use it; phone remote, plugins and assistant will use the same commands.

mpv is reached in two ways behind one interface: as a separate program with its own window (`anuvox play`), and as a library inside Anuvox (`anuvox-app`). Every test scenario runs over both.

## Done

| Requirement | State |
| --- | --- |
| FR-FUT-004 control interface | 45 commands, one state, versioned |
| FR-PLAY-001, 012 controls and speed | Done, except the seek bar and menus of the window |
| FR-PLAY-003 Dub, Mixed, Original | Done |
| FR-PLAY-010, 011 | Plays anything without AI, models or a dub. A prepared dub plays until it is switched off for that film (a decision, now in the requirements). Subtitles stay off while a dub plays, until asked for |
| FR-PLAY-013 to 016 tracks, languages, delays | Done. External audio and subtitles can be added and come back with the film; subtitles with a similar name load by themselves |
| FR-PLAY-017 chapters | Commands and list done |
| FR-PLAY-018 queue | Done: files, folders, direct links, move, remove, shuffle, repeat, next episode in natural order (2 before 10) |
| FR-PLAY-019, 049 resume, history, always saved | Done. After `kill -9`, two seconds were lost (at most five) |
| FR-PLAY-020 single pictures, screenshots | Done |
| FR-PLAY-021, 048 outputs | Done: choice, boost to 200 %, volume and delay remembered per output |
| FR-PLAY-023 shortcuts | Any key to any command. Mouse actions belong to the window |
| FR-PLAY-047 decoder switch | Command and state done, only lightly tested; the display belongs to the window |
| FR-SRC-002 links | Direct links to a file work. **Links to sites such as YouTube are milestone M4 and untested**: yt-dlp needs a JavaScript runtime that mpv does not pass on by itself |
| NFR-PERF-006 first picture within 1.5 s | 745 to 762 ms from the command, plain mpv 594 to 637 ms (720p film) |
| NFR-PERF-008 picture within 150 ms after a seek | 720p film: yes (median 45 ms). **4K HEVC: not exactly (median 485 ms)**, but 35 ms to the nearest key picture. Commands have a `rough` option, so the window can jump at once while dragging and settle exactly on release |

## Found and fixed on the way

- Switching from the dub to the original in the middle of a line left the film at 15 % volume.
- Exported subtitles appeared by themselves over a dubbed film, although the dub is there to avoid reading.
- The dub ignored the volume. It now follows mpv's own curve exactly (measured 0.125 at volume 50).
- After a pause inside a line, the original was loud for 0.3 s. Measured before 0.59 to 0.74, now 0.16.
- Two quick key presses counted as one.
- Films without sound, live streams and anything without a dub were refused.
- Settings of a separately installed mpv changed Anuvox's behaviour. They no longer apply; FR-PLAY-030 will allow them on purpose.
- mpv kept playing when Anuvox was killed. It now ends with it.

## Tests

138 automated tests, 45 of them whole-player scenarios against real mpv; repeated runs of about a thousand scenarios had no failure. Two tools measure the real sound:

- `tools/sync-check.sh`: dub +7 to +9 ms from the film, also after seek and pause.
- `tools/play-through.sh`: the whole 10 minute film through `anuvox play`: 129 of 130 dubbed lines found in the recording, +7 to +11 ms from the film, no drift. The same as M1 measured with the code this replaced.

## Windows check

The test program is ready for the owner's Windows computer and passed dry runs on Linux and under Wine. Only the run on the real computer decides the gate. Details: [M0-results.md](M0-results.md), "Slint gate spike, item 3".

## Open in M2

What is missing in the window (above), choosing the quality of a single online video (FR-PLAY-024, the general setting is there), automated builds for Linux, Windows and macOS.
