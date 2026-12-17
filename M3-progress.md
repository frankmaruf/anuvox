# Anuvox M3: Dubbing in the app, design and progress

**State 2026-12-18:** the dub button works. A film can be dubbed while it is watched, and prepared as a whole from the window. Tested with the real recognizer and voice, once briefly with the real Claude, otherwise with stand-ins, always on an invisible screen and silently. **The owner has not heard it yet.**

Started before M2 has had its week of real use (see requirements, section 13, M3). What is built here does not depend on how that week goes: films without a dub play as before, and a dub remains something that can be switched off.

## For the owner to try

1. Open a film in another language and press the button with the wave (or Ctrl+D). The first time, choose a language. The film stands still for about 20 to 30 seconds, then runs with the new voice.
2. Jump somewhere else in the film. It waits once more, about 15 to 20 seconds.
3. Open the transcript (Ctrl+T, or the first button at the top right), click a line, search a word.
4. In the dub menu (right button on the dub button): "Prepare the whole film", and afterwards "Save a copy with this dub".
5. Settings, Dubbing: "Listen" to the four voices. **Which one is good enough in Bengali is for the owner's ear to say.**

## Measured on the owner's computer

Ten minutes of the Japanese film into Bengali, real recognizer and voice. The translator was a stand-in that takes five seconds per answer, except where Claude is named.

| | Result | Wanted |
| --- | --- | --- |
| First dubbed line after pressing the button, nothing known of the film | **19.3 s** with Claude, 20.5 to 21.8 s with the stand-in; 41 s while the computer was building Anuvox beside it | 30 s |
| The film runs with the dub | 22 s with Claude | |
| The same when the words are already written down | 7.5 s | |
| Waiting after a jump of seven minutes into a talkative scene | **about 18 s**, once; no stop afterwards | 30 s |
| Watching all ten minutes while they are dubbed | waited once at the start, **never again** (twice measured, before and after the last changes) | no gaps in 30 minutes |
| Dubbing the ten minutes, beside the watching | 373 s, 1.6 times as fast as the film | |
| Pictures lost while recognition and voice work beside the film | 0 | 0 |
| Starts of 160 known lines found within 300 ms | 135, as with the whole film at once | as before |
| Programs still running one second after the window was killed hard | 0 | 0 |

Not measured: thirty minutes without a gap (the test film has ten), and films with much more talk. 25 lines a minute are about what voice and recognition can do here; beyond that the film will wait now and then.

## What works

| Requirement | State |
| --- | --- |
| Look-ahead while watching (section 3, FR-PIPE-001 to 004, 006), FR-DUB-006, 007 | Done. Stays five minutes ahead, waits where needed, follows jumps, offers the original after ten seconds |
| FR-CACHE-001, 003 prepare in advance | Done in the window too, with progress, time left and a message at the end. It goes on when another film is opened, steps aside for one that is watched, and ends with the program; it continues when asked again |
| FR-DUB-010 a copy with the dub as another sound track | Done, also from the window. Never overwrites anything, and leaves nothing behind when it is stopped |
| FR-TS-001 to 004 transcript | Done: follows the film, jumps by a click, search, saving as SRT, VTT, text and Markdown in either language or both |
| FR-CC-004, 009 Claude profiles | Done: list with login and plan, add by choosing the folder, remove, switch. A change counts from the next question on |
| FR-DUB-005 voices | Four kinds per language for OmniVoice, with "Listen". Other engines are chosen in the settings file |
| FR-ASR-001 spoken language | Found by itself and checked at up to three places when unsure. The window cannot correct it yet, the command line can (`--from`) |
| The sound track that is heard is the one that is dubbed | Done (`--track` on the command line) |

Found on the way: the glass of the window had shown a frozen picture since it was built (see M2), closing the window in the middle of a dub would have started programs without end, subtitles that had come on by themselves counted as the user's choice.

## Not done yet

- **Existing subtitles as the source** (FR-ASR-005, 008). Would skip recognition and its mistakes. The most useful next step.
- **Speakers with their own voices** (FR-ASR-007, FR-DUB-008). One voice speaks everybody. Needs another model.
- **Choosing between several dubs** of the same language (FR-DUB-014): they are stored side by side, the window plays the newest. `anuvox play --dub NUMBER` takes another.
- The short guide at the first dub. The settings already say what is missing.
- Correcting the spoken language or a line by hand, a list of films to prepare, the size limit for stored dubs (FR-CACHE-002).
- **Keys in the system keyring**: in M3's list, but nothing needs one yet. It comes with the first engine that does (M5).
- Films from the internet (M4). The button does not appear there.
- On Windows none of this has run.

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
| `anuvox-app` | Dub button and menu, waiting sign, transcript, Claude profiles, voices, saving a copy |

The player knows the studio only as an interface, as it knows mpv. Tests use a stand-in.

### Rules

- **Waiting.** When the next words are not dubbed yet, the film waits and says so. After ten seconds it offers to go on with the original sound. It goes on by itself when five seconds are ready and the next words are among them: the voice is faster than the film, so more only makes the start longer, and going on into silence only means stopping again at the next line. A setting turns waiting off.
- **A jump** to a place that is not ready turns all work to the new place: the voice stops in the middle, recognition leaves a piece half heard. A question that is with Claude is always answered and kept, because the plan has paid for it.
- **The voice goes first** on the graphics chip, and recognition works in runs of four stretches of speech, so that the voice never waits long for it.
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

## Tests

170 automated tests, among them the pieces of a film with beeps as speech, the studio with stand-ins for every program, and four new player scenarios over both connections to mpv. The tour of the window has 79 steps, 20 of them about dubs, voices and the transcript.

- `tools/stand-ins/`: programs that take the place of recognition, Claude and voice. No model, no account, no cost.
- `cargo run --release -p anuvox-studio --example first_line -- FILM bn 0 600`: how long until the first line, and whether the dub stays ahead. Uses the real settings, and so the Claude plan named there.
- `anuvox-app FILM --check FILE --check-dub bn`: lost pictures while a dub is being made.
