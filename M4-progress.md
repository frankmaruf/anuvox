# Anuvox M4: Films from the internet

**State 2026-12-18:** a pasted address plays, with a choice of quality, and is dubbed as a film on this computer is: from the site's subtitles where they fit, otherwise by listening. Something that cannot be played says why in plain words. **YouTube is not checked yet**: the yt-dlp on this computer (2026.12.06, from the system) is now refused by YouTube, and Anuvox's own, current yt-dlp waits for the owner to switch it on (below).

## For the owner to try

1. Settings, Advanced: switch on **"Keep yt-dlp current"**. Anuvox then fetches yt-dlp from its makers' releases (checked against the checksums they publish) and lets it update itself once a day. The next start uses it. Without it, YouTube answers this computer with "403 Forbidden".
2. Paste a YouTube address (Ctrl+V), for example a short film in Japanese. More, Quality: choose 480p; the film goes on from where it was, and keeps that quality next time.
3. The dub button works as for a file. A film with subtitles made by people is dubbed from them.
4. A TED talk: `https://www.ted.com/talks/ken_robinson_do_schools_kill_creativity`. For a Bengali dub, TED's own Bengali subtitles are spoken as written, with no Claude at all.
5. `anuvox prepare ADDRESS --to bn` prepares a whole film from the internet ahead of watching.

## Measured

| | Result |
| --- | --- |
| Asking yt-dlp what an address is | 2.5 to 2.8 s (YouTube, TED) |
| Fetching the sound alone, 21 minutes of YouTube | 3.7 s (in the morning, before YouTube refused) |
| A stretch cut from the site against the same from the fetched file (YouTube, plain file) | 0 ms apart |
| The same from a stream in parts (TED, HLS) | 2.4 s apart: such sound is fetched first, never cut from the site |
| TED talk into Bengali from its own Bengali subtitles: first dubbed line | **22.7 s**, then no stop |
| The same in the window on the invisible screen | dubbed from TED's Bengali subtitles; 466 pictures, none lost |
| archive.org, a film of 1947 in Spanish (one file with picture and sound, no sound alone) | 24 to 55 s per minute cut from the AVI; 9.9 s from its MP4, which is now taken first. Slow: such sites suit "Prepare the whole film" |
| Failures, as yt-dlp said them | example.com: "this site is not one that Anuvox can play from"; a Netflix film: "nothing to play was found at this address. Sites that sell films usually protect them (DRM)"; a removed YouTube video: "the video is not there any more" |

The acceptance check of M4 asks for three YouTube videos and one other site, played and dubbed. TED passes. **The three YouTube videos are open** until yt-dlp is current.

## What works

| Requirement | State |
| --- | --- |
| FR-SRC-002 addresses | Pasted, dropped, on the command line. One film by any of its addresses: `youtu.be/ID`, `watch?v=ID&t=30`, `shorts/ID` and an address that names a list too are one film, with one dub and one place to go on from |
| FR-SRC-003 failures | yt-dlp's reason in plain words, with its own sentence after it: unsupported, DRM, login, not in this country, no connection, too many requests, gone. A site that answers later is tried again; the rest is not |
| FR-SRC-006 yt-dlp current | Built, **off until switched on** (Settings, Advanced). Fetched from the address in the settings, checked against the published checksums, run once before it is used, the one before kept as `yt-dlp.old`; mpv's own way to the internet uses the same yt-dlp. Off because it fetches a program and runs it: the owner decides |
| FR-PLAY-024 quality | More, Quality: the qualities the site has, from 360p to 2160p and sound only. A change goes on from the same place and is kept for that film; the default is in Settings, Playback |
| M3 dubbing for addresses | As for files. The sound alone is fetched beside the work and read from the site until it is there, where the site allows reading from the middle exactly |
| FR-ASR-005 for sites | Subtitles made by people (never those a machine made) in the dub's language, the spoken one and English are fetched beside the sound. Subtitles a site gives for one video share its clock: TED's Bengali ones, too coarse to be checked by themselves, go by the clock of its English ones |
| FR-CACHE-003 `prepare ADDRESS` | Fetches sound and subtitles first, then prepares |
| Live streams | Played; not dubbed (M8), with a reason |

## Design

- **Identity.** YouTube addresses become `youtube:ID`; others are the address without the parts that only say where a click came from. The player, the studio and the stored dubs all use it.
- **yt-dlp is asked three times for a film, by three parts that do not wait for each other**: mpv to play it, the player for the quality menu and failures, the studio for the dub. Each answer takes about three seconds, and none of them holds the film up.
- **Sound.** Fetched into `online/` in Anuvox's data folder when the site has it alone; read from the site until then, where it is a plain file (exact to the sample). A stream in parts is fetched first. A site with only whole films is read from the middle, never fetched whole. Unused for a week, it goes; fetching it again takes seconds.
- **The site's word for the spoken language** is believed; a file's own word is not (the test film says English and speaks Japanese).
- mpv is told to play one film of an address that names a list: the queue is Anuvox's (lists are FR-SRC-007, S).

## Not done yet

- **YouTube with a current yt-dlp**, the three videos of the acceptance check: waits for "Keep yt-dlp current".
- A site that has only whole films (archive.org) dubs slowly while watching.
- Lists and channels as a queue, SponsorBlock, logins through a browser, keeping a video, the dub as a separate file for a stream: S items, after M6.
- Windows: yt-dlp comes with the program there (M7).

## Tests

203 automated tests. `tools/stand-ins/yt-dlp` answers for addresses without asking any site; the player plays and dubs a film through it, changes quality in place, and says why an unsupported address fails; the studio dubs one end to end and leaves nothing running. Real sites were asked only by hand, a few times.
