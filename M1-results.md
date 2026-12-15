# Anuvox M1: Offline dub of a local file

**Status:** built and measured 2026-12-15. Waiting for the owner to listen. M0 is still open (voice and translation verdicts), so the voice is provisional: OmniVoice on the GPU, "female, young adult, moderate pitch".

## Acceptance (requirements section 13)

Test file: first 10 minutes of the Japanese short film used in M0 (720p, 131 lines), Japanese to Bengali.

| Criterion | Result |
| --- | --- |
| A 10 minute clip plays start to finish | Played completely through `anuvox play` into a silent virtual output and recorded. 600.0 s, no interruption |
| Dub lines start within 300 ms of the original lines | 129 of 130 planned within 300 ms of the detected start, the latest 0.35 s. Heard in the recording: +7 to +10 ms from plan on 129 of 130 lines, no drift. Against known truth (synthetic clips), line start detection is within 300 ms for 36 of 40 lines, median about 40 ms |
| No line is cut off | No overlaps. Clips located in the track from first to last word. At most 1.25x faster (18 lines) |
| SRT export of both languages is correct | Both files parse with 131 entries and no overlaps. Whether the translation is *good* is the owner's call |
| The muxed file has the dub as a selectable second track, original unchanged | mpv lists and selects `Bengali (Anuvox dub)`. Video and first track are stream copies. Checksum of the original is identical. VLC was not tried |

Speed: 10 minutes prepared in **301 s, 2.0x real time** (recognition 70 s, translation 53 s, voice 171 s). Hindi with the transcript already there: about 2.5 minutes of work.

## What was learned

- **Whisper's timestamps cannot be trusted.** With its own `--vad` they were up to 3 s off, and its token times are on a different clock. Anuvox now runs voice detection on the full audio, cuts windows with the silence kept, and starts each line at a detected speech onset. Recognition also got better that way.
- **cpal's default buffer on PulseAudio is about 2 s.** Steady playback hid it; after a seek the old dub kept playing. With a 40 ms buffer the first line after a seek is on time. Found by `tools/sync-check.sh`, which measures the real player.
- **The voice engine fails silently on one-letter lines.** Near-silent clips are dropped and the original is heard.
- **Loudness differs per film.** The dub is matched to the film's own speech level (+3 dB here), with a soft limiter.
- **An interrupted run continues.** Killed with `kill -9` in the middle of the voice stage: no engine was left running, and the next run kept the transcript, translation and 40 finished clips.

## Deviations from the requirements

- Voice clips are cached as WAV, not Opus (8.4): starting ffmpeg per clip would slow playback start. A two-hour film needs roughly 150 MB. The cache size limit (FR-CACHE-002) is not built yet.
- Speech engines run as child processes, not as libraries. An engine crash cannot take Anuvox down, and no build dependencies are needed.

## Known limits

- The voice is one person for all speakers, also for men (FR-DUB-008 is "later").
- Recognition on film audio is still about 27% off the human subtitles, partly because subtitles condense speech. Names are misheard (Aiko became Ayako). Using existing subtitles (FR-ASR-005) would fix this where they exist.
- Whether the designed voice stays the same speaker from line to line is for the owner's ear; pitch stays in one range (229 to 308 Hz).
- Not tested: films longer than 10 minutes, the real Bluetooth output (`dub.offset_ms` is there for it), Windows and macOS.
