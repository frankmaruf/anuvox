# Anuvox M6: Polish and Linux release

**State 2026-12-19, evening: built; the acceptance check passed with llama.cpp's real server; not accepted yet.** What remains is the installed package opening a film from the file manager, and the owner's judgement of the local translation, which Anuvox reads as weak in Bengali and Hindi (below). The acceptance check (requirements section 13) needs two things only the owner can do: install llama.cpp's server, which needs the owner's password, and open a film from the file manager with the package installed. Everything else of the check has passed with a stand-in for llama.cpp's server: with no network at all, a film never seen was prepared and played in English, Hindi and Bengali, with the real recognizer and voices.

Started before M5 is accepted, at the owner's request. M5 waits only on a key.

## For the owner to try

1. `sudo apt install llama.cpp-tools` (Debian's llama.cpp; its libraries are installed already, with whisper.cpp).
2. Settings, Models: "Download 3.0 GB" beside Qwen3.5 4B, or 4.6 GB beside Gemma 4 E4B. Each shows what it is for, its size and licence before anything is fetched; a stopped download goes on where it stopped. Or `anuvox models download qwen3.5-4b`.
3. Settings, Dubbing, Who translates: **This computer**. With one model downloaded, that one is used; with more, choose. Dub a film. Nothing of it leaves the computer, and no account is needed. **How well a small model translates for a spoken dub is for the owner to judge**; it is slower than a service.
4. Settings, Privacy, **Only on this computer**: Claude Code and every service whose address is elsewhere are refused, for translating and for questions; a dub waits with a plain message until one on this computer is chosen.
5. The package: `tools/package-deb.sh out/`, then `sudo apt install ./out/anuvox_0.1.0_amd64.deb`. Anuvox appears among the programs, with its icon. In Dolphin, a film's "Open with" lists Anuvox; choosing it as the default is the owner's choice (Anuvox never takes it). A second film opened that way while Anuvox is open plays in the open window.
6. `anuvox backup anuvox.tar`, and on another computer (or user) `anuvox restore anuvox.tar`, with Anuvox closed. Settings, Advanced, "Back up everything" writes the same file; a file chosen there is replaced only once the new one is whole.

## What works

| Requirement | State |
| --- | --- |
| FR-FUT-002, section 7 local translation | "This computer" is always there, in Who translates and Who answers, with no key. Anuvox starts llama.cpp's server itself on 127.0.0.1 (program, arguments, context and timing are settings: `[local_model]`) when there is something to translate or ask, waits until the model is loaded, and asks it through OpenAI's chat API with the same instructions, batches and answer as every other translator; the answer's form is enforced by the server's JSON schema. The translator and the assistant share one server when they use the same model. It stays loaded two minutes after its last use, as a jump in the film begins the dub anew, then ends. A server that stopped by itself is started again; one that cannot load its model says why, with its last words. A dub made here is a version of its own, "translated on this computer" |
| Small models | 30 earlier lines go along with each batch (120 for a service); a batch cut off at the model's length is asked again in halves, down to five lines, since that costs nothing here; at a provider it does not happen, as it would be paid for again. Each batch may take 15 minutes (5 at a provider) |
| No server left behind | The server reads nothing on its input, so it would outlive a killed Anuvox with gigabytes of memory. A small shell stands between them and ends it when its input, which Anuvox holds, closes, as it does however Anuvox ends, SIGKILL included (tested) |
| FR-ENG-006 models | A catalogue in `crates/anuvox-core/presets/models.toml` (data: URL, size, SHA-256, licence, what it is for): the recognizer (large and small), voice detection, OmniVoice, the speaker prints, two models for translating on this computer. Only models are fetched, never programs. A file is put in place only when its checksum is right, else thrown away; a download goes on with `Range` where it stopped, also after Anuvox was closed; there must be room for it and 500 MB more. Settings, Models shows each with its state and buttons (Download, Stop, Use, Remove after a second click); a file another downloaded model needs stays. `anuvox models` does the same from the command line |
| FR-SEC-006 local only | One place refuses: where the engines are made (Claude Code, providers, model lists), so a window, the command line or a later way of control cannot go around it; and again before every question and every batch of Claude Code, so that switching it on counts at once, also for a backend that was already running. A server on this computer (`localhost`, `127.x`, `[::1]`) counts as here; the address is read by the same parser that makes the connection, so `http://far\@localhost` is not taken for this computer. Films from the internet, their subtitles and model downloads still use the internet: they send nothing of what is watched. The privacy text says where the words of a dub go, or that they stay |
| FR-PLAY-035 file handler, one window | The desktop entry names the 120 file types mpv's names (no address schemes). Every window listens on a socket named after the data folder and its process; a film opened elsewhere goes through it to a window without a film, or, when Settings, Playback says so, replaces the one that plays; otherwise it opens a window (since 0.1.12; before, it always replaced). By the name tests and walk-throughs, with data of their own, never reach the owner's window; a socket left by a killed Anuvox is cleared. The window's Wayland name is `anuvox`, so the desktop finds its name and icon |
| FR-FUT-003 backup and restore | One tar file: settings, database (copied as it is at one moment with `VACUUM INTO`, so also while Anuvox writes to it), dub sound unless left out, models only when asked. Keys, programs and caches never. A restore refuses while a window of Anuvox with the same data is open (it is found by the socket of FR-PLAY-035, so not `anuvox play`), refuses to overwrite, and with `--replace` moves what is there into `before-restore-TIME` first; a backup from a newer Anuvox, a file that is not a backup, and any name leading outside the two folders are refused |
| FR-ENG-005 cost meter | Every answer of a paid translator brings the tokens the service counted (OpenAI's `usage`; Anthropic's, with what it read from its cache), counted for this run of Anuvox with the minutes of film they translated. Settings, Dubbing, for a provider: its price in dollars per million tokens read / written, as the service lists it for the model (none assumed: prices change; another translator forgets it), and "Spend at most", dollars per run: reached, no more is asked and the dub waits as for a used-up plan, until the limit is raised. A limit with no price is refused with a plain message, as nothing could be counted against it. "Spent in this run of Anuvox" shows tokens, about how many dollars, and about how many per hour of film. `anuvox prepare` says it at the end. The model on this computer costs nothing and is not counted. An answer that fails (cut off, refused) is not counted, though a service may charge for it |
| Linux package | `tools/package-deb.sh`: the window and the command line, stripped; the desktop entry, a scalable icon (the voice wave in the accent colour), an AppStream description; and, where they are built here, `anuvox-speakers` and OmniVoice with its own ggml (a small script puts its libraries first, as they are not the system's). Programs that come with Anuvox are found in `lib/anuvox` beside the folder of Anuvox's own, wherever that is. Dependencies from `dpkg-shlibdeps`, plus ffmpeg; whisper.cpp, its Vulkan backend, llama.cpp, yt-dlp and espeak-ng recommended. 37 MB |

## Checked

- 277 automated tests (without the libmpv build of the player tests), clippy clean. New: the server started at the first batch and not before, shared, kept and ended, started again, its errors, halving, the lines that go along, a killed parent; downloads (whole, stopped and continued, a server that ignores `Range`, a wrong checksum, no room, no network); the catalogue; local only for translating and for questions (the stand-in Claude Code is never started); the settings rows; one window; backup and restore.
- Each new safety claim was checked by breaking it: without the refusal in the engines, local only lets Claude Code translate (test fails); without the watching shell, the server outlives a killed parent (test fails); with a plain file copy instead of `VACUUM INTO`, what was still in the database's journal is lost (test fails).
- **The acceptance check, with a stand-in for llama.cpp's server**, on the final code (`364f1a4`) (`tools/offline-check.sh`, a network namespace with only the loopback: the internet was shown unreachable and this computer reachable first): a 2-minute piece of the Japanese test film, never seen, prepared into English (51 s), Hindi (28 s) and Bengali (27 s), 19 of 19 lines each, with whisper.cpp and OmniVoice on the graphics chip; then each played through `anuvox play` into a silent output and recorded: 19 of 19 dubbed lines heard, in all three. The stand-in "translates" every line into "অনুবাদ N", so this shows the way, not a translation.
- `tools/dub-commands-check.sh` with the real recognizer and voices, on the final code: every step did what it should.
- **The package, without installing it**, on the final code (`tools/package-check.sh` on the hidden screen, settings of its own): unpacked; `anuvox needs` from it finds the programs that come with it (only the models are missing on a fresh computer), and its OmniVoice starts with its own libraries; found by the desktop as if installed, chosen for `video/x-matroska` in settings of its own; `kde-open film10.mkv` started the packaged window with the film; `gio open` of a second film while it was open played it there, and no second window opened.
- The window walk-through on the final code (`364f1a4`), on mains power (still the power-saver profile): **118 steps, 0 failed**, the new ones among them (This computer chosen to translate, the way to Models, Models with its buttons, local only on and off, the backup row, the second provider in the lists). The two steps that failed on battery in M5 passed, which makes the battery their likely cause.

## With llama.cpp's real server (2026-12-19, evening)

The owner installed `llama.cpp-tools` (Debian's 1.1.0, build 12774). Qwen3.5 4B was downloaded through Anuvox's own downloader (3.0 GB, checksum right) into a folder for checks, not the owner's.

| | Seen |
| --- | --- |
| Start | Model loaded in 5.6 s, on the graphics chip (Vulkan, Radeon 780M) |
| Answer's form | The JSON schema is kept to |
| A request longer than the context | Refused with 400 and `exceed_context_size_error`, as assumed: such a batch is halved |
| The assistant's transcript tool | Called correctly |
| **Thinking** | **Found and fixed.** Despite `--reasoning-budget 0`, the model thought for 5,000 tokens (15,000 characters) before an answer of 200, four and a half minutes at 19 tokens a second; the first offline check failed on it. `--reasoning off` is now among the usual arguments, and an answer may be at most 256 + 160 tokens a line, so that a model that loops or thinks is stopped soon and asked again in halves, down to one line. Since: 26 to 170 tokens an answer, no thinking |
| **Names** | **Found and fixed.** In English the model listed 30 whole lines as "names", which then went into every later batch. Only short names and terms are kept now, never a whole line of the batch, at most 60 |
| Speed | 147 lines (10 minutes of film) in 3.3 minutes into Bengali or English, 3.8 into Hindi: about 3 times faster than the film, while nothing else runs |
| Memory | The server's own memory 711 MB at most; with the recognizer, the voice and the model at work together the computer never had less than 8.2 GB available (sampled every second) |

**The acceptance check passed** (`tools/offline-check.sh` with `/usr/bin/llama-server`, at `c549f88`): with no network, a 2-minute piece of the film never seen before was prepared into English (78 s), Hindi (74 s) and Bengali (66 s), 19 of 19 lines each, and played: 19 of 19 dubbed lines heard in each.

**But the translation is weak, by Anuvox's own reading** (the owner's judgement decides; the side-by-side file is `~/anuvox-m6-review/translation_on_this_computer.md`, Qwen beside Claude and the film's human English, all 147 lines in three languages). English is mostly right. Bengali and Hindi have many lines wrong in meaning, and they differ from run to run: "Mom" (ママ) became "মামা" / "मामा", maternal uncle, in one run of each; names are guessed differently in every run (愛子ちゃん as "আয়শী ছেলে", 隆 as "লং" or "तल"); one Hindi line kept a Japanese word (最近). A model of 4 billion parameters is probably too small for Bengali and Hindi dubs. Gemma 4 E4B, the other model offered, is being downloaded to compare (the connection broke at 48 % and the download went on from there, slowly).

## More for watching (2026-12-22)

Pictures over the seek bar, repeating a part, the sleep timer, and media keys (FR-PLAY-026, 027, 034, 032). 292 automated tests, the libmpv build of the player tests included. The walk-through has 142 steps; on battery `dub-subtitles-refused` and `copy-saved` failed, as they did in the same place before the changes. Media keys were tried on the real window with `busctl` on a bus of its own; a real keyboard's keys and Plasma's media controls were not. Windows on the hidden screen leave the user's media keys alone (`ANUVOX_NO_MEDIA_KEYS`).

## Memory (measured 2026-12-22, version 0.1.5)

On this computer (graphics share the RAM): the window took 74 MB idle and 114 MB while playing 1080p, plus some 210 MB of graphics memory. `whisper-cli` peaked at 167 MB plus 925 MB graphics, `omnivoice-tts` at 493 MB plus 970 MB. They already take turns and end when the dub is far enough ahead, so only one is there at a time. The dub's sound used to be decoded whole in memory (48 KB per second of speech, some 170 MB for an hour); now only what lies from 5 s behind to 30 s ahead of the film is.

## Windows (2026-12-22, version 0.1.6)

The owner asked for Linux and Windows releases on GitHub. `tools/package-windows.sh` builds with mingw and packs mpv's library and ffmpeg (LGPL build); the workflow "windows", started by hand, runs it and tries the result on GitHub's Windows. There the command line read a film with the bundled ffprobe, and the window played one for 30 s: 439 pictures, a jump in 153 ms, drawn by the processor (Mesa) because that machine has no graphics chip.

Decided for the owner: the zip is a player only. Not in it: the dubbing engines (none has run on Windows; OmniVoice has no Windows build here, and ending Claude Code cleanly relies on Unix), yt-dlp, an installer. Not tried: a real PC, sound, clicks. The licence is GNU GPL, version 3 or later, since 0.1.7 (decided for the owner, who wants Anuvox public and free of charge): it goes with mpv's GPL and Slint's free terms. `tools/third-party.py` collects the licences of the libraries for both packages.

## What the owner asked for on 2026-12-26 (built 2026-12-27)

- "Prepare the whole film" offered only the language that was heard or preferred, and a second language replaced the first without a word. Now it lists all three, and they are made one after the other.
- Making subtitles, clearing storage, resetting settings, the pin and the small player, and the settings for picture, sound and subtitles: see FR-ASR-009, FR-CACHE-002, FR-PLAY-061, 031, 028 and 029.
- KDE's window manager was asked on a hidden screen whether the window is kept on top and where the small player stands; `tools/hidden-screen.sh` now passes on that screen's own bus (`ANUVOX_KWIN_BUS`), so that a test never moves windows on the owner's desktop.
- Even loudness is a compressor, not mpv's usual normalizer: that one looks seconds ahead and would hold the sound back.
- Subtitles with the real recognizer (`examples/subtitles.rs` under `tools/with-real-engines.sh`): three English sentences of a computer voice came out word for word and in time, 9 s for half a minute of film. Translated ones were tried only with the stand-in translator.
- Not tried: the pin on X11 and Windows (it compiles there), the return from the small player with the owner's own window frames, made subtitles in Bengali and Hindi with a real translator, and films with much noise.

## Enhancing the picture (2026-12-28)

Asked for by the owner ("video enhance type of something"). Two small shaders of our own (`crates/anuvox-player/src/shaders`) and mpv's own scaler and debanding; mpv reads shaders only from files, so they are written to a temporary folder when Strong is first used.

Measured on a hidden screen of 2560x1600 (30 s each, one after the other, while the owner's own Anuvox was open). No picture was lost at any level.

| Film | Level | Graphics memory | Graphics chip busy |
| --- | --- | --- | --- |
| 360p, in the window | off / light / strong | 124 / 142 / 159 MB | 2 / 5 / 7 % |
| 1080p, full screen | off / light / strong | 580 / 624 / 770 MB | 21 / 48 / 58 % |
| 4K, full screen | off / light / strong | 760 / 810 / 1002 MB | 21 / 54 / 62 % |

The program's own memory grew by 2 to 8 MB. Off is as version 0.1.10 was: 577 MB of graphics memory for both with the 1080p film. Stepping down was tried with a shader that is far too heavy: Strong became Light and then Off, each with a message. A minimized window draws nothing, which mpv counts as lost; that is not taken for a film that runs badly (tried). So a chip that loses more than nine of ten pictures is not helped either. A shader that a driver refuses is left out by mpv, and the film is shown all the same (tried with a broken one). Not tried: other graphics chips, Windows, and what the owner's eyes say.

## Not done yet

- A translation model good enough for Bengali and Hindi on this computer: Qwen3.5 4B is weak there (above); Gemma 4 E4B is untried until its download ends (it is larger, 4.6 GB). Lowering the server's temperature, which now is its own default, might make runs alike; not tried.
- The window with the real server: the dub button and the assistant on "This computer" have been tried only through the command line and the tests.
- Local only is checked before every batch of every translator, but no test switches it on in the middle of a dub through a provider elsewhere (the stand-in services are all on this computer); a dub restarts within a second of the change anyway, and is then refused where the engines are made (tested).
- The cost meter has seen only the stand-in's counts; Claude Code's plan is not metered (it reports a price at list rates that its plan does not charge).
- The installed package and a double click in Dolphin: the owner's step (it needs the password too).
- The "S" items of section 5.0, in an order of Anuvox's choosing, as the owner left it. Built: clear speech (FR-PLAY-053), recent items (FR-SRC-005), and on 2026-12-22 pictures over the seek bar (FR-PLAY-026), repeating a part (027), media keys and the desktop's "now playing" (032), the sleep timer (034). Next in line: private session (057), settings import in the window (037).
- A restore is done from the command line with Anuvox closed; the window only backs up.
- The models folder cannot be moved to another disk from the settings yet (section 8.4 asks for it).
- Anuvox's own programs in the package name no folder of this computer (built with the paths remapped). In the two that come with it but were built elsewhere, `anuvox-speakers` and OmniVoice with its ggml, `tools/package-deb.sh` replaces it, and it stops if any is left.
- AppStream: the id is not a reverse domain name (a warning).
- Bringing the open window to the front when a film is handed to it: Wayland lets a program do that only with a token from the one that opened the film; it is asked to show itself, which KDE may not do.
- macOS: not built, as the owner asked. Windows: asked for on 2026-12-22, see "Windows" above.
- Two windows that make dubs at the same time each run their own engines, and so need the memory twice. Clearing the sound of dubs in one window spares only that window's film.

## What only the owner can give

1. ~~`sudo apt install llama.cpp-tools`~~ done 2026-12-19; the check has run with it.
2. Whether a small model's Bengali and Hindi are good enough to listen to.
3. `sudo apt install ./anuvox_0.1.0_amd64.deb`, and a double click on a film in Dolphin.
