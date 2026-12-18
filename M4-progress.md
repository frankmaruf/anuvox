# Anuvox M4: Films from the internet

**State 2026-12-18, evening: M4 is done.** A pasted address plays, with a choice of quality, and is dubbed as a film on this computer is: from the site's subtitles where they fit, otherwise by listening. Something that cannot be played says why in plain words. The acceptance check passes: three YouTube videos and a TED talk played and dubbed in the window, and unsupported and DRM addresses say why.

**A correction.** The note of the afternoon said YouTube refused the yt-dlp on this computer and that a current yt-dlp was needed. That was wrong. YouTube refuses *some formats of some videos* (for example the sound formats 251, 140 and 251-drc of one video, with "403 Forbidden"), changing from one request to the next, and gives the others. yt-dlp goes to its next choice only when a format is missing, never when it is refused, so the fetch failed. Anuvox now tries the next format itself (below).

## For the owner to try

1. Paste a YouTube address (Ctrl+V), for example a short film in Japanese. More, Quality: choose 480p; the film goes on from where it was, and keeps that quality next time.
2. The dub button works as for a file. A film with subtitles made by people is dubbed from them.
3. A TED talk: `https://www.ted.com/talks/ken_robinson_do_schools_kill_creativity`. For a Bengali dub, TED's own Bengali subtitles are spoken as written, with no Claude at all.
4. `anuvox prepare ADDRESS --to bn` prepares a whole film from the internet ahead of watching.
5. Optional: Settings, Advanced, **"Keep yt-dlp current"**. Anuvox then fetches yt-dlp from its makers' releases (checked against the checksums they publish) and lets it update itself once a day. It is not needed for YouTube today. The yt-dlp from the system warns that it lacks YouTube's "challenge solver" (a separate part, `yt-dlp-ejs`, which the system package does not have and the makers' own builds include), and that some formats may therefore be missing. Whether the makers' build makes YouTube faster here is not measured: I was not allowed to run it here.

## Measured

| | Result |
| --- | --- |
| Asking yt-dlp what an address is | 2.5 to 2.8 s (YouTube, TED) |
| Fetching the sound alone, 21 minutes of YouTube | 3.7 s in the morning; about 5 s in the evening, after one to three refused formats |
| A stretch cut from the site against the same from the fetched file (YouTube, plain file) | 0 ms apart |
| The same from a stream in parts (TED, HLS) | 2.4 s apart: such sound is fetched first, never cut from the site |
| TED talk into Bengali from its own Bengali subtitles: first dubbed line | **22.7 s**, then no stop |
| The same in the window on the invisible screen | dubbed from TED's Bengali subtitles; 466 pictures, none lost |
| archive.org, a film of 1947 in Spanish (one file with picture and sound, no sound alone) | 24 to 55 s per minute cut from the AVI; 9.9 s from its MP4, which is now taken first. Slow: such sites suit "Prepare the whole film" |
| YouTube, first dubbed line into Bengali (stand-in translator, voices and speakers real) | Japanese short film `W1NtnGiXQVo`, three sound formats refused, from its Japanese subtitles: **34.2 s**. Spanish TEDx talk `XUqrvbsTfck`, by listening: **26.8 s**. Japanese TEDx talk `cjtmDEG-B7U`, from its Japanese subtitles: **21.5 s**. Before the evening's changes: 73.7, 39.7 and 66.8 s |
| The same three in the window on the invisible screen, two runs each | Played and dubbed; second runs 722, 817 and 530 pictures, **none lost**. The first run of each waits for the first dubbed line, as a dub that begins does. Once, mpv itself was refused the sound 251; the player opened the film again without it, and it played |
| Subtitles from YouTube | 8 to 11 s each, now all at once; once "429 Too Many Requests", told and fetched on the next try |
| Failures, as yt-dlp said them | example.com: "this site is not one that Anuvox can play from"; a Netflix film: "nothing to play was found at this address. Sites that sell films usually protect them (DRM)"; a removed YouTube video: "the video is not there any more" |

The acceptance check of M4 asks for three YouTube videos and one other site, played and dubbed, and a clear message for an unsupported or DRM address. **All of it passes.**

## What works

| Requirement | State |
| --- | --- |
| FR-SRC-002 addresses | Pasted, dropped, on the command line. One film by any of its addresses: `youtu.be/ID`, `watch?v=ID&t=30`, `shorts/ID` and an address that names a list too are one film, with one dub and one place to go on from |
| FR-SRC-003 failures | yt-dlp's reason in plain words, with its own sentence after it: unsupported, DRM, login, not in this country, no connection, too many requests, gone. A site that answers later is tried again; the rest is not |
| FR-SRC-006 yt-dlp current | Built, **off until switched on** (Settings, Advanced). Fetched from the address in the settings, checked against the published checksums, run once before it is used, the one before kept as `yt-dlp.old`; mpv's own way to the internet uses the same yt-dlp. Off because it fetches a program and runs it: the owner decides |
| Refused formats | The studio and `prepare` fetch the sound again without a format the site refused, up to 6 formats. The player sees mpv's own "Failed to open" for an address among the formats yt-dlp gave, and opens the film again without that format from where it was, up to 5 times. Without this, a refused sound left the picture running silently and the dub waiting |
| FR-PLAY-024 quality | More, Quality: the qualities the site has, from 360p to 2160p and sound only. A change goes on from the same place and is kept for that film; the default is in Settings, Playback |
| M3 dubbing for addresses | As for files. The sound alone is fetched beside the work and read from the site until it is there, where the site allows reading from the middle exactly |
| FR-ASR-005 for sites | Subtitles made by people (never those a machine made) in the dub's language, the spoken one and English are fetched beside the sound. Subtitles a site gives for one video share its clock: TED's Bengali ones, too coarse to be checked by themselves, go by the clock of its English ones |
| FR-CACHE-003 `prepare ADDRESS` | Fetches sound and subtitles first, then prepares |
| Live streams | Played; not dubbed (M8), with a reason |

## Design

- **Identity.** YouTube addresses become `youtube:ID`; others are the address without the parts that only say where a click came from. The player, the studio and the stored dubs all use it.
- **yt-dlp is asked three times for a film, by three parts that do not wait for each other**: mpv to play it, the player for the quality menu and failures, the studio for the dub. Each answer takes about three seconds, and none of them holds the film up.
- **Sound.** Fetched into `online/` in Anuvox's data folder when the site has it alone, before the subtitles; read from the site until then, where it is a plain file (exact to the sample). A read from the site gives way to the file the moment the file is complete, and gives up after 10 s of silence: a site that refuses or crawls no longer holds the first line back. A stream in parts is fetched first. A site with only whole films is read from the middle, never fetched whole. Unused for a week, it goes; fetching it again takes seconds.
- **Formats are left out by id, quoted** (`[format_id!='251']`): unquoted, yt-dlp compares an id that looks like a number as a number, and leaves nothing out.
- **The site's word for the spoken language** is believed; a file's own word is not (the test film says English and speaks Japanese).
- mpv is told to play one film of an address that names a list: the queue is Anuvox's (lists are FR-SRC-007, S).

## Not done yet

- A site that does not name the spoken language (the Spanish TEDx talk): its subtitles in that language are not fetched, and the film is dubbed by listening.
- A site that has only whole films (archive.org) dubs slowly while watching.
- Lists and channels as a queue, SponsorBlock, logins through a browser, keeping a video, the dub as a separate file for a stream: S items, after M6.
- Windows: yt-dlp comes with the program there (M7).

## Tests

208 automated tests. `tools/stand-ins/yt-dlp` answers for addresses without asking any site, with picture and sound apart as YouTube gives them, and can refuse a format; the player plays and dubs a film through it, changes quality in place, plays on when a format is refused, and says why an unsupported address fails; the studio dubs one end to end, also with a refused format, and leaves nothing running. A site that never answers gives way to the fetched file within a second. Real sites were asked only by hand, a few times.
