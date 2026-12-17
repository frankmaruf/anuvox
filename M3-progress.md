# Anuvox M3: Dubbing in the app, design and progress

**Started 2026-12-18**, before M2 has had its week of real use (see requirements, section 13, M3). What is built here does not depend on how that week goes: the player's core stays as it is, and a dub remains something that can be switched off.

## Design: a dub is made of pieces

`prepare` from M1 worked on the whole film, stage after stage. A film of two hours then needs an hour before its first line can be heard. Watching and preparing now use the same way of working, so that each continues what the other began:

- The film is divided into **pieces of about a minute**. A piece ends in the longest silence within ten seconds of the full minute, so no sentence is cut, and two neighbours always agree on their border without knowing each other.
- Every piece goes through recognition, translation and voice. Three pieces can be under way at once, one in each stage.
- **Preparing** takes the pieces from first to last. **Watching** begins with the piece under the playhead and stays a few minutes ahead. Earlier pieces are skipped until someone goes there or prepares the whole film.
- Text, translation and voice of every line are stored when they exist. Stopping is therefore nothing special: the work is dropped, its programs end, and the next start finds what was finished.
- A dub says which stretches of the film it covers (`ready`). Within a piece the stretch grows line by line, so the first line can be heard before its piece is complete.

Measured before building, on the owner's computer, for one minute of film (13 lines): cutting out the sound 0.2 s, finding speech 0.6 s, recognition 6 s, translation about 5 s, voice 17 to 22 s, its first line after 3 s.

Two assumptions were checked first:

- **Speech can be found piece by piece.** On ten minutes of the film a piece finds partly other starts than a run over everything (18 of 135 differ). Against two clips with 160 known line starts both are equally good: 123 within 300 ms each way, so the differences are chance, not loss. Listening a few seconds before the cut changes nothing. The sound cut out of the middle of a film is the same as in the whole film to within 1 ms.
- **Recognition and voice take turns on the graphics chip.** At the same time, beside a running film, voice needed 86 s for 27 s of speech. In turn it needs 22 s and recognition 6 s, almost as without a film. In every case no picture of the film was lost, 4K included.

### Who does what

| Part | Task |
| --- | --- |
| `anuvox-core::prepare` | Pieces, the three stages, storing. Knows no concrete engine |
| `anuvox-studio` (new) | Builds the engines from the settings (until now in the command line), and runs the work on a thread of its own with its own database connection |
| `anuvox-player` | Three commands more (make a dub, the whole film, stop). Passes the playhead on, takes finished lines into the running sound, waits when the film is faster than the dub |
| `anuvox-app` | Dub button, waiting sign, transcript, Claude profiles |

The player knows the studio only as an interface, as it knows mpv. Tests use a stand-in.

### Rules

- **Waiting.** When the next words are not dubbed yet, the film waits and says so. After ten seconds it offers to go on with the original sound. It goes on by itself when five seconds are ready: the voice is faster than the film, so more only makes the start longer. A setting turns waiting off.
- **A jump** to a place that is not ready drops the work at the old place and begins at the new one.
- **Errors** never stop a film: the original is heard, the reason is shown, and the work tries again by itself.
- **Claude profile, model and voice** are read again before every piece, so a change in the settings counts from the next one on.
- **The transcript's lines are not part of the player's state**, which is copied many times a second. The window reads them when they change.
- **A dub starts where the film is**, not where the piece begins: lines before the playhead are spoken only when someone goes back or prepares the whole film.
- **Music is ready too.** A piece without speech counts as covered.
- **Line numbers** come from the piece and the place in it, so they do not depend on the order of the work.
- **Borders.** The last line of a piece has time until the border. If it still runs over, the next line starts later, as everywhere; all lines of the dub are laid out together after every change.
- **Loudness** is measured on the first ten lines and then stays for the one who is watching. When the whole film is done it is measured once more, for the next time.
- **The spoken language** is asked for once per film and kept. If the recognizer is not sure (below 80 %), up to three pieces are asked and the surest answer counts.
- **Names and terms** are kept per film and language, outside the translator, so a jump or a new profile keeps them.
- **A used-up Claude plan** is not asked again for 15 minutes. Other errors wait 1, 2, 4 minutes and so on, at most 30.
- **Waiting is a state of its own**, not a pause: keys, the settings page and the memory of places must not take it for one.
- **Dubs made before** have no note about what they cover, which means everything. Preparing a finished film again costs nothing.
