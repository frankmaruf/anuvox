# Anuvox M2: Desktop player, progress

**State 2026-12-15:** the player's core is built and tested without picture and sound. Anuvox's own window is not started: it waits for the owner's approval of the mockups (FR-UI-004) and for the check on the owner's Windows computer (requirements 8.3). M2 itself passes only after a week of real use.

## Structure

One controller talks to mpv. Everything else sends it commands and reads its state, both plain data that can be written as JSON (FR-FUT-004). The command line and the keys are its first users; window, phone remote, plugins and assistant will use the same commands.

mpv is reached in two ways behind one interface: as a separate program with its own window (used now), and as a library inside Anuvox (needed for drawing the picture in Anuvox's window). Every test scenario runs over both.

## Done

| Requirement | State |
| --- | --- |
| FR-FUT-004 control interface | 44 commands, one state, versioned |
| FR-PLAY-001, 012 controls and speed | Done, except the seek bar and menus of the window |
| FR-PLAY-003 Dub, Mixed, Original | Done |
| FR-PLAY-010, 011 | Plays anything without AI, models or a dub. A finished dub is used until the user switches it off; the choice is remembered per film |
| FR-PLAY-013 to 016 tracks, languages, delays | Done. External audio and subtitles can be added; subtitles with a similar name load by themselves |
| FR-PLAY-017 chapters | Commands and list done |
| FR-PLAY-018 queue | Done: files, folders, links, move, remove, shuffle, repeat, next episode in natural order (2 before 10) |
| FR-PLAY-019, 049 resume, history, always saved | Done. After `kill -9`, two seconds were lost (at most five) |
| FR-PLAY-020 single pictures, screenshots | Done, except copying to the clipboard |
| FR-PLAY-021, 048 outputs | Done: choice, boost to 200 %, volume and delay remembered per output |
| FR-PLAY-023 shortcuts | Any key to any command. Mouse actions belong to the window |
| FR-PLAY-047 decoder switch | Command and state done; the display belongs to the window |

## Found and fixed on the way

- The dub ignored the volume. It now follows mpv's own curve exactly (measured 0.125 at volume 50).
- After a pause inside a line, the original was loud for 0.3 s. Measured before 0.59 to 0.74, now 0.16.
- Two quick key presses counted as one.
- Films without sound, live streams and anything without a dub were refused.
- Settings of a separately installed mpv changed Anuvox's behaviour. They no longer apply; FR-PLAY-030 will allow them on purpose.
- mpv kept playing when Anuvox was killed. It now ends with it.

## Tests

88 automated tests, 20 of them whole-player scenarios against real mpv. Those ran 25 times in a row (500 scenarios) without a failure. `tools/sync-check.sh` measures the real sound: dub +7 to +9 ms from the film, also after seek and pause.

## Open in M2

Window, settings page, online quality choice (FR-PLAY-024), keeping the screen awake inside Anuvox's own window (mpv's window does it already), automated builds for Linux, Windows and macOS.
