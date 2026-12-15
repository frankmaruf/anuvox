# Anuvox

Listen to a video in your own language: Anuvox recognizes the speech of a film, translates it and speaks it in Bengali, Hindi or English, in time with the picture.

Status: milestone M1, a command line tool for local files. The desktop player is milestone M2. What it should become is in [anuvox-requirements.md](anuvox-requirements.md), the measurements behind the design are in [M0-results.md](M0-results.md) and [M1-results.md](M1-results.md).

## Use

```sh
anuvox prepare film.mkv --to bn          # make the dub (interrupt it any time, it continues)
anuvox play film.mkv                     # watch in mpv with the dub
anuvox prepare film.mkv --to bn --mux    # also write film.anuvox.mkv with the dub as a second audio track
anuvox export film.mkv                   # transcript and translation as SRT files
anuvox transcribe film.mkv               # only recognize the speech, print it as SRT
anuvox profile list                      # Claude Code profiles, and which one translation uses
```

The original file is only ever read. `--from ja` overrides the detected language. Each language keeps its own dub; `play --to hi` chooses one.

## Needs

- `ffmpeg`, `mpv`
- whisper.cpp tools (`whisper-cli`, `whisper-vad-speech-segments`) and, for GPU speed, its Vulkan backend
- Claude Code, logged in, for translation
- A voice engine: `omnivoice-tts` from [omnivoice.cpp](https://github.com/ServeurpersoCom/omnivoice.cpp) (tested at commit `c860954`), or `espeak-ng` as a robotic fallback
- Models in `~/.local/share/anuvox/models/` (names in the settings)

Settings are in `~/.config/anuvox/config.toml`. Add a Claude profile with `anuvox profile add NAME FOLDER` and choose it with `anuvox profile use NAME`. With a Bluetooth headset that plays late, `dub.offset_ms` moves the dub.

Privacy: audio never leaves the machine. The recognized text goes to Claude for translation.

## Develop

```sh
cargo test --workspace && cargo clippy --workspace --all-targets
tools/sync-check.sh                      # measures dub timing and ducking on a silent virtual output
tools/check-dub.py film.anuvox.mkv latest   # finds every line in a finished dub track
```

Put build output elsewhere with a local `.cargo/config.toml` (`[build] target-dir = "..."`, ignored by git). `spikes/` is throwaway code from M0.
