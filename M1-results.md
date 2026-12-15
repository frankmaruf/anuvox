# Anuvox M1: Offline dub of a local file

**Status:** built and measured 2026-12-15. Waiting for the owner to listen. M0 is still open (voice and translation verdicts), so the voice is provisional: OmniVoice on the GPU, "female, young adult, moderate pitch".

## Acceptance (requirements section 13)

Test file: first 10 minutes of the Japanese short film used in M0 (720p, 131 lines), Japanese to Bengali.

| Criterion | Result |
| --- | --- |
| A 10 minute clip plays start to finish | Played completely through `anuvox play` into a silent virtual output and recorded. 600.0 s, no interruption |
| Dub lines start within 300 ms of the original lines | **Measured in three parts.** (1) Finding the start: on synthetic clips with known line times, `anuvox transcribe` is within 300 ms for **36 of 40** lines, median 36 ms; the misses are one-word lines that were not recognized as their own line. On the film, 95 of 131 starts are within 300 ms of a human subtitle cue (median +87 ms), but cue times are loose, so **whether it feels in time is for the owner to judge by watching**. (2) Placing the dub: 129 of 130 lines at most 300 ms after the detected start, the latest 0.35 s. (3) Playing it: +7 to +10 ms on the 129 of 130 lines found in the recording, no drift |
| No line is cut off | No overlaps, at most 1.25x faster (18 lines). 128 of 130 clips located in the finished track at both ends. The other two are the same cheer (চিয়ার্স!): their start matches, their end fades out under a loud crowd |
| SRT export of both languages is correct | Both files parse with 131 entries and no overlaps. Whether the translation is *good* is the owner's call |
| The muxed file has the dub as a selectable second track, original unchanged | mpv lists and selects `Bengali (Anuvox dub)`. Video and first track are stream copies. Added track against the original in 19 undubbed gaps: 0.0 ms apart, also in a test file whose audio starts 1.5 s late. Checksum of the original is identical. VLC was not tried |
| Every clip speaks its own line | Hindi run (killed and resumed): for 105 of 105 lines with enough text, the recognized clip is closest to its own translation out of all 131 |

Speed: 10 minutes prepared in **301 s, 2.0x real time** (recognition 70 s, translation 53 s, voice 171 s). Hindi with the transcript already there: about 2.5 minutes of work.

## What was learned

- **Whisper's timestamps cannot be trusted.** With its own `--vad`, 28 of 40 known lines were within 300 ms, single film lines were more than 1 s early, and its token times are on a different clock. Anuvox now runs voice detection on the full audio, cuts windows with the silence kept, and starts each line at a detected speech onset.
- **cpal's default buffer on PulseAudio is about 2 s.** Steady playback hid it; after a seek the old dub kept playing. With a 40 ms buffer the first line after a seek is on time. Found by `tools/sync-check.sh`, which measures the real player.
- **The voice engine fails silently on one-letter lines.** Near-silent clips are dropped and the original is heard.
- **Loudness differs per film.** The dub is matched to the film's own speech level, with a soft limiter. This film needed almost nothing (-0.4 dB); `prepare` prints the value.
- **Five long-term problems were fixed the same day** (requirements section 18): dubs no longer hold absolute paths and were opened under another home folder with the film renamed; finished clips moved from the cache folder to the data folder; a dub with another voice no longer replaces the first; voice engines are settings; a line can carry its speaker.
- **An interrupted run continues.** Killed with `kill -9` in the middle of the voice stage: no engine was left running, and the next run kept the transcript, translation and 40 finished clips.

## Deviations from the requirements

- Voice clips are cached as WAV, not Opus (8.4): starting ffmpeg per clip would slow playback start. A two-hour film needs roughly 150 MB. The cache size limit (FR-CACHE-002) is not built yet.
- Speech engines run as child processes, not as libraries. An engine crash cannot take Anuvox down, and no build dependencies are needed.

- FR-DUB-003: lines that are too long are sped up (at most 1.25x) and then translated shorter. The v1.4 idea of generating a line at its slot length is not built.
- FR-CACHE-003: progress is shown, but no estimated time remaining and no notification at the end.
- FR-DUB-010: the dub as a separate audio file is not offered yet, only as a track in a copy.

## Known limits

- The voice is one person for all speakers, also for men (FR-DUB-008 is "later").
- Recognition on film audio is still about 27% off the human subtitles, partly because subtitles condense speech. Names are misheard (Aiko became Ayako). Using existing subtitles (FR-ASR-005) would fix this where they exist.
- Whether the designed voice stays the same speaker from line to line is for the owner's ear; pitch stays in one range (229 to 308 Hz).
- Not tested: films longer than 10 minutes, a visible mpv window and a real audio output (everything was measured silently), the real Bluetooth delay (`dub.offset_ms` is there for it), Windows and macOS.
