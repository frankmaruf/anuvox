# Anuvox M2: Desktop player, progress

**State 2026-12-15:** the player's core is built and tested, mostly without picture and sound. One short run opened a real window; **nobody has watched anything with it yet**. Anuvox's own window is not started: it waits for the owner's approval of the mockups (FR-UI-004) and for the check on the owner's Windows computer (requirements 8.3). M2 itself passes only after a week of real use.

## Structure

One controller talks to mpv. Everything else sends it commands and reads its state, both plain data that can be written as JSON (FR-FUT-004). The command line and the keys are its first users; window, phone remote, plugins and assistant will use the same commands.

mpv is reached in two ways behind one interface: as a separate program with its own window (used now), and as a library inside Anuvox (needed for drawing the picture in Anuvox's window). Every test scenario runs over both.

## Done

| Requirement | State |
| --- | --- |
| FR-FUT-004 control interface | 42 commands, one state, versioned |
| FR-PLAY-001, 012 controls and speed | Done, except the seek bar and menus of the window |
| FR-PLAY-003 Dub, Mixed, Original | Done |
| FR-PLAY-010, 011 | Plays anything without AI, models or a dub. A prepared dub plays until it is switched off for that film (a decision, now in the requirements). Subtitles stay off while a dub plays, until asked for |
| FR-PLAY-013 to 016 tracks, languages, delays | Done. External audio and subtitles can be added and come back with the film; subtitles with a similar name load by themselves |
| FR-PLAY-017 chapters | Commands and list done |
| FR-PLAY-018 queue | Done: files, folders, direct links, move, remove, shuffle, repeat, next episode in natural order (2 before 10) |
| FR-PLAY-019, 049 resume, history, always saved | Done. After `kill -9`, two seconds were lost (at most five) |
| FR-PLAY-020 single pictures, screenshots | Done, except copying to the clipboard |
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

98 automated tests, 30 of them whole-player scenarios against real mpv; repeated runs of about a thousand scenarios had no failure. Two tools measure the real sound:

- `tools/sync-check.sh`: dub +7 to +9 ms from the film, also after seek and pause.
- `tools/play-through.sh`: the whole 10 minute film through `anuvox play`: 129 of 130 dubbed lines found in the recording, +7 to +11 ms from the film, no drift. The same as M1 measured with the code this replaced.

## Windows check

The test program is ready for the owner's Windows computer and passed dry runs on Linux and under Wine. Only the run on the real computer decides the gate. Details: [M0-results.md](M0-results.md), "Slint gate spike, item 3".

## Open in M2

Window, settings page, online quality choice (FR-PLAY-024), keeping the screen awake inside Anuvox's own window (mpv's window does it already), automated builds for Linux, Windows and macOS.
