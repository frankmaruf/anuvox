# Anuvox

Listen to a video in your own language: Anuvox recognizes the speech of a film, translates it and speaks it in Bengali, Hindi or English, in time with the picture.

Status: the window plays films, dubs them while they are watched, and shows what is said. The same works from the command line. New and little used so far. What it should become is in [anuvox-requirements.md](anuvox-requirements.md), the measurements behind the design are in [M0-results.md](M0-results.md), [M1-results.md](M1-results.md), [M2-progress.md](M2-progress.md), [M3-progress.md](M3-progress.md), [M4-progress.md](M4-progress.md), [M5-progress.md](M5-progress.md) and [M6-progress.md](M6-progress.md).

## Screenshots

![A film with the controls hidden; the thin line at the top shows how much is played](docs/screenshots/film.jpg)

| | |
|---|---|
| ![Start page with the films to go on with](docs/screenshots/start.jpg) | ![Choosing the language of the dub](docs/screenshots/dub-menu.jpg) |
| ![A small picture over the seek bar](docs/screenshots/seek-bar.jpg) | ![Sleep timer](docs/screenshots/sleep-timer.jpg) |
| ![Settings for dubbing](docs/screenshots/settings-dubbing.jpg) | |

The film in the pictures is *Tears of Steel*, (CC) Blender Foundation | mango.blender.org, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).

## Download

Anuvox is free: nothing to buy, no account with Anuvox, no advertisements. The [releases](https://github.com/frankmaruf/anuvox/releases) have a Debian package for Linux and a zip for Windows. The Windows one is a preview: it plays films, but does not make dubs yet. The Debian package is built on Kali and needs a system as new (glibc 2.43 or later); on older ones, build it yourself (below).

## Use

```sh
anuvox-app film.mkv                      # Anuvox's own window; without a name it shows the last films
anuvox prepare film.mkv --to bn          # make the whole dub in advance (interrupt it any time, it continues)
anuvox play film.mkv                     # watch, with the dub if there is one
anuvox play film.mkv --to bn             # watch, and dub it meanwhile
anuvox play season1/                     # a folder plays in order; several names make a queue
anuvox play                              # go on with what was open last time
anuvox history                           # what was played, and where it stopped (--clear forgets it)
anuvox prepare film.mkv --to bn --mux    # also write film.anuvox.mkv with the dub as a second audio track
anuvox prepare film.mkv --to bn --subtitles off   # listen even when the film has subtitles (or: a track number, a file)
anuvox export film.mkv                   # transcript and translation as SRT files
anuvox transcribe film.mkv               # only recognize the speech, print it as SRT
anuvox dubs film.mkv                     # all dubs made for a file; choose one with --dub NUMBER
anuvox profile list                      # Claude Code profiles, and which one translation uses
anuvox models                            # models to download, their size, and which are there and in use
anuvox models download qwen3.5-4b        # a model for translating on this computer; `models use NAME` uses it
anuvox backup anuvox.tar                 # everything in one file (not the keys); `anuvox restore anuvox.tar`
```

In the window, the button with the wave dubs the film while you watch. The film waits a moment for the voice, about half a minute the first time. A right click on it offers the other languages and preparing the whole film. Several languages can be asked for; they are made one after the other. The first time, a short guide asks for your language. Every speaker gets a voice of their own (man, woman or child) when `anuvox-speakers` is installed (tools/speakers). The dub menu also corrects the language the film was heard as, and lists the versions of a dub to choose or delete. Dub sound is kept within 5 GB; the dubs heard longest ago give theirs up first, and their words stay.

A film with subtitles, inside it or beside it (`film.en.srt`), is dubbed from them when they fit it: faster, nothing is misheard, and English subtitles need no translation for an English dub. Settings, Dubbing turns this off; the dub menu switches for one film.

**Make subtitles** (the subtitle menu) writes subtitles by listening: in English, Hindi or Bengali, translated the same way as a dub. They begin where the film is, appear as they come, stand in the subtitle menu as "Made by Anuvox", and are there again the next time. The words are shared with dubs, so a film that is dubbed already gets them for nothing, and subtitles in the spoken language need no translator. The same menu saves a copy of the film with them inside, for other players.

Addresses work like files: paste one (Ctrl+V) to play it, choose its quality under More, Quality, and dub it with the same button; `anuvox prepare ADDRESS --to bn` prepares one ahead. The site's subtitles are used where they fit. When a site refuses one format of a video, Anuvox takes another. Settings, Advanced, "Keep yt-dlp current" fetches yt-dlp from its makers and keeps it so. See [M4-progress.md](M4-progress.md).

Ask about the film with Ctrl+K or the speech bubble at the top: Claude Code answers with your Claude login, or a service you add in Settings, Assistant (Anthropic, OpenAI, DeepSeek, Moonshot, OpenRouter, a server on this computer), with its key kept in the system keyring. The conversation goes on when you change the backend. Before Claude Code writes a file, runs a command, goes on the internet or reads outside the folders you allowed, it asks you; words spoken in a film never act by themselves. Translating for dubs can go through such a service too, instead of Claude Code (Settings, Dubbing, Who translates). See [M5-progress.md](M5-progress.md).

**With no account and no internet:** under Who translates (and Who answers), "This computer" is a model Anuvox runs itself with llama.cpp's server (`sudo apt install llama.cpp-tools`). Settings, Models downloads one, with its size shown first, and every model the dub needs; a stopped download goes on where it stopped. Settings, Privacy, "Only on this computer" refuses Claude Code and every service elsewhere. See [M6-progress.md](M6-progress.md).

The original file is only ever read. `--from ja` overrides the detected language. Each language keeps its own dub; `play --to hi` or `--to original` chooses one, and the choice is remembered for that film.

Anuvox remembers for every film: position, audio and subtitle track, delays and the chosen dub, also after a crash and when the file was renamed. It remembers for every sound output: volume, delay, the sound booster and clear speech.

Under Sound: **Clear speech** lifts voices over music and effects and calms the bass, for quiet dialogue; the **Sound booster** makes a quiet film louder than full volume, from 100 % up to 400 % (+18 dB), held under full scale so that it does not crackle. The dub grows with it. The volume itself stops at 100 %, also for the up key, the wheel and mpv's own keys. While clear speech is on, surround sound is played as stereo.

Subtitles stand above the buttons while those are shown, and go back to their place when they are hidden. While the buttons are hidden, a thin line at the very top shows how much of the film is played (Settings, Playback, "Line at the top of the film"). The film plays on while the settings are open, unless "Pause while the settings are open" is chosen there.

Pointing at the seek bar shows a small picture of that place, for films on this computer. Under More (or a right click): **Repeat a part** marks its start, then its end, and the third click lets it go, for a line to hear again; **Sleep timer** pauses the film after some minutes, or stops when it ends, with the next one in the queue waiting.

**On top:** the pin at the top right (Ctrl+P) keeps the window over all others. **Small player** (More, or Ctrl+M) leaves only the picture, without a frame, in a corner and always on top; drag it anywhere, Escape or a double click brings the whole window back. Its size and corner are in Settings, Playback. Tried on KDE under Wayland; it is built for X11 and Windows too, but not tried there. Other Wayland desktops let only the user do it, from the window's own menu.

**Enhance the picture:** the wand at the top right, or Ctrl+E. Light enlarges small films more sharply and takes the stripes out of skies and dark scenes; Strong also cleans noise and makes edges crisper. Hold "Hold to compare" in its menu, or the key `b`, to see the film as it is. It happens on the graphics chip while the film plays: the file is not changed, pictures saved in the window show it as it is, and detail that was never recorded does not come back. It is off at first and needs nothing then. When a film does not run smoothly with it, Anuvox does less for that film by itself and says so.

**Settings** also hold the picture (brightness, contrast, colour, shadows, no black bars), the film's bass, treble and even loudness, the look of subtitles, and the jump of the arrow keys. **Settings, Storage** shows what Anuvox keeps, how much and where (the sound of dubs, made subtitles, words, cache, conversations), and clears each by itself or all at once. Films, models, settings and keys are not touched by that. Every section can be reset, or all settings together; the old ones can be brought back.

**Several films at once:** a film clicked in the file manager while another plays opens in a window of its own; a window without a film is used first. Settings, Playback can have it replace the film that plays instead. Ctrl+O and dropping a file still open it in that window.

The keyboard's and headset's media keys control Anuvox, and the desktop's media controls show what plays (Linux, through MPRIS).

## Keys

All of mpv's usual keys work (space, arrows, `f`, `m`, `9` and `0`, `[` and `]`, `j` for subtitles). In Anuvox's window, up and down change the volume, Ctrl with left and right jumps a minute, Ctrl+V opens a copied link or file, Ctrl+O chooses a file, Ctrl+C copies the picture, Ctrl+L shows the queue, `c` the chapters and `i` the picture facts. Ctrl+D switches the dub on and off, Ctrl+T shows what is said. A click pauses, a double click is full screen, the wheel is the volume, the right button opens a menu. Different in Anuvox:

| Key | Does |
| --- | --- |
| `>` `<` | Next and previous in the queue |
| `#` | Next audio track, then the dubs |
| `D` | Dub, dub with the original clearly audible, original |
| `s` `S` | Screenshot with and without subtitles, into `Pictures/Anuvox` (folder and format: Settings, Picture) |
| Backspace | Normal speed |
| Ctrl+P, Ctrl+M | Keep the window on top; the small player |
| Ctrl+E, `b` | Enhance the picture: light, strong, off; the picture as it is while held |
| `l` | Repeat a part: its start, its end, off |

All keys can be changed in the window under Settings, Shortcuts. In the settings file any key can send any command, also with details the window does not offer. All commands are in [control.rs](crates/anuvox-player/src/control.rs):

```toml
[shortcuts]
"Ctrl+RIGHT" = { do = "skip", by = 60.0 }
"B" = { do = "sound", to = { dub = "bn" } }
"o" = { do = "output_delay", to = -0.1 }
"m" = "none"                 # this key does nothing
"TAB" = { window = "queue" }  # only in Anuvox's window: queue, chapters, transcript, dub, facts, browse, settings, on_top, mini, enhance, compare
```

## Needs

- `ffmpeg`, `mpv`
- whisper.cpp tools (`whisper-cli`, `whisper-vad-speech-segments`) and, for GPU speed, its Vulkan backend
- Claude Code, logged in, for translation, or a service reached with a key (`[translation] provider` and `provider_model`), or llama.cpp's `llama-server` (package `llama.cpp-tools`) and a model from Settings, Models, to translate on this computer
- A voice engine: `omnivoice-tts` from [omnivoice.cpp](https://github.com/ServeurpersoCom/omnivoice.cpp) (tested at commit `c860954`), or `espeak-ng` as a robotic fallback
- Models in `~/.local/share/anuvox/models/` (names in the settings): Settings, Models or `anuvox models` downloads them

Settings are in `~/.config/anuvox/config.toml`. Add a Claude profile with `anuvox profile add NAME FOLDER` and choose it with `anuvox profile use NAME`. `player.audio_languages` and `player.subtitle_languages` choose tracks by language, for example `["ja", "jpn"]`.

Privacy: audio never leaves the machine. The recognized text goes to Claude for translation, or to the provider chosen to translate.

Moving to another computer: `anuvox backup FILE` there, `anuvox restore FILE` here (keys are entered again; models downloaded again, or `--with-models`). Copying `~/.local/share/anuvox/` and `~/.config/anuvox/` works too. Dubs are found again by the content of the film, also when the file was renamed or moved.

Installing: `tools/package-deb.sh out/` builds a Debian package (`sudo apt install ./out/anuvox_*.deb`): Anuvox appears among the programs and in the file manager's "Open with" for every film and sound file mpv plays. A film opened from there while Anuvox is open plays in that window.

## Add a voice engine

Any program works that stays open, reads one text per line and writes one WAV file (mono, 16 bit) per line to its output. It needs only settings:

```toml
[voice_engines.mine]
program = "my-tts"
args = ["--model", "{models}/tts/mine.bin", "--lang", "{lang}", "--voice", "{voice}"]

[voices.bn]
engine = "mine"
voice = "ria"
```

## Develop

```sh
cargo test --workspace && cargo clippy --workspace --all-targets
cargo test --workspace                   # needs mpv, libmpv-dev, ffmpeg and dbus-daemon; `-p anuvox-cli` builds without libmpv
tools/sync-check.sh                      # measures dub timing, ducking and volume on a silent virtual output
tools/hidden-screen.sh tools/window-tour.sh out film.mkv   # clicks through the whole window on an invisible screen
tools/hidden-screen.sh tools/window-check.sh film.mkv      # measures it: first picture, lost pictures, seeks
tools/hidden-screen.sh tools/drop-check.sh a.mkv b.mkv     # drags real files onto it with a simulated mouse
tools/play-through.sh film.mkv bn          # plays a whole film silently and finds every dubbed line in the sound
tools/offline-check.sh film.mkv 120 llama-server MODEL.gguf en hi bn   # prepare and play with no network at all
tools/package-deb.sh out && tools/hidden-screen.sh tools/package-check.sh out/anuvox_*.deb a.mkv b.mkv
tools/windows-test.sh film.mkv 4k.mkv out   # packs the picture test for a Windows computer
tools/package-windows.sh out               # the zip for Windows; the workflow "windows" on GitHub also starts it there
tools/check-dub.py film.anuvox.mkv latest   # finds every line in a finished dub track
```

Put build output elsewhere with a local `.cargo/config.toml` (`[build] target-dir = "..."`, ignored by git). `spikes/` is throwaway code from M0.

## Licence

Copyright © 2026 frankmaruf. Anuvox is free software under the [GNU General Public License, version 3 or later](LICENSE), without any warranty: use it, pass it on and change it; whoever passes on a changed Anuvox gives its source under the same licence.

Of others, under their own licences: the fonts in `crates/anuvox-app/fonts/` (SIL Open Font License 1.1), `vendor/smithay-clipboard` (MIT), the notices in `packaging/licences/`, and the pictures of *Tears of Steel* (CC BY 3.0). [Slint](https://slint.dev) is used under the GPL. The packages carry the licences of everything in them. Models are downloaded by you and have licences of their own, shown before each download; some may not allow commercial use.

Anuvox is a project of its own, not connected with Anthropic, mpv or the makers of the other programs and services it can use.
