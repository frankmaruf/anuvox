# Anuvox M3: Dubbing in the app, design and progress

**State 2026-12-18, evening:** everything of M3 in the requirements is built and its acceptance check passes with the stand-in translator: the dub button, watching and preparing, subtitles as the source, a voice for each speaker, versions, the spoken language corrected in the window, a size limit for dub sound, and the guide at the first dub. Keys in the keyring wait for M5, as recorded. Real Claude was not used today. Tested with the real recognizer and voice, once briefly with the real Claude, otherwise with stand-ins, always on an invisible screen and silently. **The owner has not heard it yet.**

Started before M2 has had its week of real use (see requirements, section 13, M3). What is built here does not depend on how that week goes: films without a dub play as before, and a dub remains something that can be switched off.

## For the owner to try

1. Open a film in another language and press the button with the wave (or Ctrl+D). The first time, choose a language. The film stands still for about 20 to 30 seconds, then runs with the new voice.
2. Jump somewhere else in the film. It waits once more, about 15 to 20 seconds.
3. Open the transcript (Ctrl+T, or the first button at the top right), click a line, search a word.
4. In the dub menu (right button on the dub button): "Prepare the whole film", and afterwards "Save a copy with this dub".
5. Settings, Dubbing: "Listen" to the four voices. **Which one is good enough in Bengali is for the owner's ear to say.**
6. A film with subtitles, inside it or beside it as `film.en.srt`: the dub takes its words from them, and the first line comes sooner. The dub menu says so and offers "Listen to the film instead". English subtitles and an English dub need no translation at all, and so no Claude.
7. **Voices for speakers:** dub a film first as it is (one voice), then choose "A voice for each speaker" in the dub menu: another version is made beside it. "Versions of this dub" switches between the two while the film runs. **Only the owner's ear can say whether the made-up voices are good enough**, in Bengali most of all.
8. The dub menu says what the film was heard as ("Heard as Japanese"); a wrong one can be corrected there, and "Find it by listening" goes back. A correction translates the film again through Claude.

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

**From subtitles** (the same film, its human English subtitles, real speech detection and voice):

| | Result |
| --- | --- |
| First line of an English dub (the subtitles are spoken as written) | **12.8 s**, of which 2.7 s make sure the film does not speak English already; 115 lines, none more than 0.3 s late. Claude was not started once (counted by the stand-in) |
| First line of a Bengali dub (stand-in translator, five seconds per answer) | 18.9 s |
| Reading the subtitles and finding where they belong, once per film | about 5 s |
| The same in the window on the invisible screen, a film with `film.en.vtt` beside it | English dub from the subtitles, no picture lost |

**The acceptance check of M3** (requirements, section 13), on 37 minutes of Japanese (the drama and the talk of M0 joined), into Bengali, real recognizer and voice, the stand-in translator with five-second answers, idle computer:

| | Result | Wanted |
| --- | --- | --- |
| Thirty minutes watched from the start while they are dubbed, one voice | waited once, 24.8 s at the start, **never again** (380 lines) | no dub gaps |
| The same with a voice for each speaker | waited once, 24.9 s at the start, **never again** | no dub gaps |
| A jump of ten minutes ahead, one voice | the film waited **26.4 s** once, then ran on | within 30 s |
| The same with a voice for each speaker, three runs | **28.8, 27.5 and 13.0 s**, once each, then ran on | within 30 s |
| Pictures lost in the window while the engines work with a voice per speaker (`--check --check-dub bn`, film10, the second time on the same data, so that the film runs) | **0 of 722**, the jump 49 ms. The first time the film stands while its first words are made, and the check's jump lands where nothing is ready, so it waits there (9 to 12 s); 0 lost as well | 0 |

Not measured: films with much more talk. 25 lines a minute are about what voice and recognition can do here; beyond that the film will wait now and then.

## What works

| Requirement | State |
| --- | --- |
| Look-ahead while watching (section 3, FR-PIPE-001 to 004, 006), FR-DUB-006, 007 | Done. Stays five minutes ahead, waits where needed, follows jumps, offers the original after ten seconds |
| FR-CACHE-001, 003 prepare in advance | Done in the window too, with progress, time left and a message at the end. It goes on when another film is opened, steps aside for one that is watched, and ends with the program; it continues when asked again |
| FR-DUB-010 a copy with the dub as another sound track | Done, also from the window. Never overwrites anything, and leaves nothing behind when it is stopped |
| FR-TS-001 to 004 transcript | Done: follows the film, jumps by a click, search, saving as SRT, VTT, text and Markdown in either language or both |
| FR-CC-004, 009 Claude profiles | Done: list with login and plan, add by choosing the folder, remove, switch. A change counts from the next question on |
| FR-DUB-005 voices | Four kinds per language for OmniVoice, with "Listen". Other engines are chosen in the settings file |
| FR-ASR-001, 002 spoken language | Found by itself and checked at up to three places when unsure. The dub menu says what it was heard as and takes a correction ("Heard as Japanese"), as `--from` does; the language named counts for the film from then on, listening begins anew in it, and the dub made so is a version of its own beside the first. "Find it by listening" goes back: the first dub is found again as it was, at no cost |
| FR-DUB-014 versions | The dub menu lists the versions of a language with voice, source and date. One is chosen by a click and stays chosen for the film; a version made with other settings than today's is heard as far as it goes and not gone on with. "Delete the others" keeps the one that is heard. Sound shared with other versions stays |
| FR-CACHE-002 size limit | Settings, Dubbing: at most 5 GB of dub sound by default. The dubs heard longest ago give theirs up first, whole, after a dub is finished and at each start; their words stay, so making them again costs the voice only, never Claude. A button removes all but the open film's. Sound no dub needs goes after a day. Tried on a copy of the owner's data: of 346 sound files (23 MB, two dubs), the 63 that no dub uses (4 MB, left from earlier runs) would go at the next start; no dub |
| FR-ASR-007, FR-DUB-008 speakers | A voice print and the pitch of each line tell speakers apart; every speaker gets a voice of their own kind (man, woman, child), kept for the film. Switchable; needs `anuvox-speakers` |
| The dubbing guide (section 10) | The first press of the dub button, with no language chosen: language, whose Claude plan translates and whether it is logged in, what is missing, a voice to listen to. It asks Claude nothing and can be left |
| The sound track that is heard is the one that is dubbed | Done (`--track` on the command line) |
| FR-ASR-005, 008 subtitles as the source | Done for subtitle tracks with text inside the film and files beside it. Checked against the speech, moved and stretched to fit, refused when they belong to another cut. A setting, a choice per film in the dub menu, `prepare --subtitles` |

Found on the way: the glass of the window had shown a frozen picture since it was built (see M2), closing the window in the middle of a dub would have started programs without end, subtitles that had come on by themselves counted as the user's choice.

## Not done yet

- Correcting a line by hand (FR-TS-006) and a list of films to prepare: S items, which section 18.3 puts after M6.
- **Keys in the system keyring**: in M3's list, but nothing needs one yet. It comes with the first engine that does (M5).
- Films from the internet (M4). The button does not appear there. Their subtitles (FR-ASR-005 for sites) come with them.
- Subtitles as pictures (Blu-ray, DVD) would have to be read first; such films are listened to. Searching subtitles online (FR-PLAY-039) is not built.
- Subtitles inside a film are read by reading the whole file, once, before the first line of its first dub: a film of 2 GB took 1.4 s from this computer's SSD when it was not in memory, 0.4 s when it was. From a hard disk it would be about 15 s per 2 GB (not measured).
- A film spoken in the dub's language with subtitles in it is refused, as when listening; that costs one language detection, once.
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

## Design: a voice for each speaker

One woman speaking every role is the first thing anyone notices (requirements, question 9). Each line now gets a speaker, and each speaker a voice of their own, kept for the whole film.

- **Who speaks** comes from a voice print of each line, made by `anuvox-speakers` (tools/speakers), a small program on sherpa-onnx with the 3D-Speaker CAM++ model (28 MB, no account). A line goes to the speaker whose prints it is most like, from a similarity of 0.3 on; otherwise a new speaker begins. A line too short for a print goes to the speaker of its kind who has said most.
- **Man, woman or child** comes from the pitch, the middle of a speaker's first nine lines: below 165 Hz a man, from 330 Hz a child. A single line is often wrong (excited voices rise high), so a speaker's kind, and with it the voice, is decided by several.
- **Only those heard often get a voice of their own.** Film sound splits people: in ten minutes of the drama, 183 lines fell to 18 "speakers", four of them with 11 to 61 lines and the rest with one to six, most likely the four heard badly. A speaker gets a place, and with it a voice, after five lines, and their kind is fixed then; places never change. Until then, and for those who never get there, a line is spoken by the voice of the placed speaker of its kind it is most like. **Known fault:** someone new speaks their first four lines in the voice of whom they are most like, then in their own (FR-DUB-008 asks for one voice throughout).
- **The first lines of a piece go in the order of the film**, a voice for each turn; the rest voice by voice, since each turn starts the engine anew. Speaking voice by voice only, the jump of ten minutes took 35.6 s; so, 28.8 s.
- **The voice**: OmniVoice makes voices up from a description. The voice of the settings goes to the first speaker of its kind; the others get, in turn, another of their kind (a young man, an older one, an elderly one; the same for women; two for children). Other voice engines have one voice, which then speaks everybody.
- **The same people everywhere.** Pieces are heard in any order, so the speakers of a film are kept with it, and who says which line is kept with each piece. Watching from the middle and then preparing the whole film gives every line the same speaker as preparing from the start (tested).
- **What it costs**: the prints of a minute of film take about half a second on the processor; a piece with three speakers starts the voice engine three times or more. With a voice per speaker (real recognizer and voices, stand-in translator, idle computer): first line of film10 after **24.5 s**; ten minutes of the drama into Bengali waited once at the start, 24.1 s, never again; the jump of ten minutes waited **28.8 s**, once.
- **The voices differ.** Each of the made-up voices said the sample sentence of each language (`--example voices`): all audible, men lower than women in every language. Asked for "moderate pitch", two Bengali men came out at 240 and 218 Hz, near a woman's 269, so men are now asked for "low" and "very low": English men 121 to 151 Hz against women 233 to 352, Hindi 133 to 188 against 275 to 382, Bengali 163 to 188 against 269 to 381. In the drama, the two main women came out at 286 Hz and the two main men at 176 and 185 (before the deeper voices). Whether they sound right is for the owner's ear: best judged with "A voice for each speaker" off first, then on.
- A dub that was begun with one voice goes on with one voice; one begun with a voice per speaker refuses to go on without `anuvox-speakers` rather than becoming another version. The dub menu makes the other kind on request ("A voice for each speaker", "One voice for everybody"), as another version; it shows the first only where speakers can be told apart. The program is looked for on the PATH and in Anuvox's own `bin` folder, so a start from the desktop finds it too.
- A dub made with speakers says so in what it is made with, so dubs made before go on with one voice, and the new one is another version beside them. Settings, Dubbing: "A voice for each speaker" turns it off.

**Measured** (with a Python copy of the clustering, the same rule as `Cast`) with the subtitle times of the public clips of M0: three talks, each with one speaker, mixed line by line (966 lines): 99.6 % of the lines landed with their own speaker's other lines, and each speaker kept 98.8 % of their lines together. On the drama with music under the speech, 228 lines fell into 11 speakers, most of them in four, which fits the film; how right that is cannot be known without someone listening. **The owner has heard no voice but the one of the settings yet.**

## Design: subtitles as the source

Subtitles are text someone has already written, usually better than any recognition of film sound, and they cost nothing to read. A new dub therefore looks for them first: the film's own tracks with text, then files named after it beside it or in a folder `Subs` (`film.en.srt`, `Subs/film/2_English.srt`). Signs only (forced tracks) are never taken.

- **Which ones.** Subtitles in the language of the dub first: they are spoken as written, with no translation (unless the film already speaks that language: then there is nothing to dub). Then those in the spoken language, since they say what is said. Then English, the most common translation, and those whose language is not named. At most three are tried. Subtitles in any other language are read only when asked for: they would be a translation of a translation, perhaps a machine's, such as a transcript Anuvox saved beside the film. Files that name two languages, as Anuvox saves a transcript with both, are never read. The file's own word for the spoken language can be wrong (the test film says English and speaks Japanese), so where it matters the language is found by listening, once.
- **Do they fit?** Six stretches of ninety seconds, spread over the film where most is said, are listened to with the speech detection (about four seconds). Where subtitles begin should be where speech begins after a pause. Every shift up to a minute either way and every common change of frame rate (25, 24 and 23.976 pictures a second, 30 and 29.97) is tried; the best must count at least 1.35 times as much as the best place that puts no stretch where it does. A stretch that clearly fits elsewhere means another cut, and the subtitles are refused. The result is kept, so this happens once per film and subtitle file.
- **Measured** on the four public clips with human subtitles of M0, moved by 2.5 s, stretched from 25 to 23.976 pictures a second, drifting by a thousandth: all 30 cases found, line starts within 0.19 s of the truth; the best place came to 1.48 to 4.46 times the best elsewhere (the lowest for the fastest speech found, 15 letters a second). The subtitles of one clip held against another clip's speech: all 24 cases refused, at most 1.15 times. Measured again on the final code. The first measure tried, how much of the time subtitles and speech cover together, failed on talks where both run without a pause, and was dropped.
- **Lines.** A subtitle belongs to the piece that holds its middle, and its line begins where its speech begins. A subtitle under which nobody speaks (credits, descriptions) is left out, and so is everything in brackets, songs, names in capitals before what is said, and styles named for signs and songs. Two people in one subtitle, each with a dash, become two lines when the speech has two beginnings there.
- **What it was made from** is part of the dub. A dub that exists is gone on with the same way, so nothing is made twice: a film half dubbed by listening goes on by listening. "Listen to the film instead" and "Read its subtitles instead" in the dub menu make another dub beside it.
- Transcripts saved from the window are named `film.anuvox.bn.srt` and never read back as the film's subtitles; files saved so before (as `film.bn.srt`) are read like any others.
- If the subtitles do not fit, the film is listened to, and the reason is in the log. Asked for by name (the menu, `--subtitles`), the dub stops with the reason instead.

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

196 automated tests, among them the pieces of a film with beeps as speech, the same with subtitles that are late, stretched, in the dub's language, inside the film or of another film, the studio with stand-ins for every program, and five new player scenarios over both connections to mpv. The tour of the window has 90 steps, 31 of them about dubs, voices, subtitles and the transcript.

- `tools/stand-ins/`: programs that take the place of recognition, Claude and voice. No model, no account, no cost.
- `tools/with-real-engines.sh COMMAND...`: runs a command with the real recognizer, voices and speaker program of the settings, the stand-in translator, and settings and data of its own, deleted afterwards. The models are only read; no Claude plan is used.
- `tools/dub-commands-check.sh FILM`: the commands of the dub menu with those engines, silently: a voice for each speaker, then one for all; the spoken language corrected, then found again; the first version chosen and grown further; the heard version refused for deletion, another deleted. Checks that a voice change and finding the language again cost no translation, and that a correction does. Passed on film10 (2026-12-19). Its first run found a fault the stand-ins had hidden: a chosen version went on with the voices and language of the last command instead of its own, and so could not grow ("made with another voice … than the settings name now"). A chosen version now goes on as it was made, and a version other than the one being made can be deleted meanwhile. Going on with a version in the language it was made in does not change the language the film was last said to speak, so what is made next is still heard in that one.
- `cargo run --release -p anuvox-studio --example first_line -- FILM bn 0 600`: how long until the first line, and whether the dub stays ahead. Uses the real settings, and so the Claude plan named there.
- `anuvox-app FILM --check FILE --check-dub bn`: lost pictures while a dub is being made.
- `cargo run --release -p anuvox-studio --example subtitle_fit -- FILM SUBTITLES VAD_MODEL [SCALE SHIFT]`: spoils subtitles on purpose and shows whether they are found again, or refused.
