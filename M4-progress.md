# Anuvox M4: Films from the internet

**State 2026-12-18, evening: M4 is done.** A pasted address plays, with a choice of quality, and is dubbed as a film on this computer is: from the site's subtitles where they fit, otherwise by listening. Something that cannot be played says why in plain words. The acceptance check passes: three YouTube videos and a TED talk played and were dubbed, and unsupported and DRM addresses say why.

**A correction.** The note of the afternoon said YouTube refused the yt-dlp on this computer and that YouTube had to wait for a current yt-dlp. YouTube does not refuse it as a whole: it refuses *some formats of some videos* (for example the sound formats 251, 140 and 251-drc of one video, with "403 Forbidden"), changing from one request to the next, and gives the others. yt-dlp goes to its next choice only when a format is missing, never when one is refused, so the fetch failed. Anuvox now tries the next format itself (below), and YouTube works with the yt-dlp of the system. *Why* YouTube refuses those formats is not known. yt-dlp warns that it lacks YouTube's "challenge solver" and that some formats may be missing; whether the makers' own build, which has it, ends the refusals is untested ("Keep yt-dlp current" is that test).

## For the owner to try

1. Paste a YouTube address (Ctrl+V), for example a short film in Japanese. More, Quality: choose 480p; the film goes on from where it was, and keeps that quality next time.
2. The dub button works as for a file. A film with subtitles made by people is dubbed from them.
3. A TED talk: `https://www.ted.com/talks/ken_robinson_do_schools_kill_creativity`. For a Bengali dub, TED's own Bengali subtitles are spoken as written, with no Claude at all.
4. `anuvox prepare ADDRESS --to bn` prepares a whole film from the internet ahead of watching.
5. Optional: Settings, Advanced, **"Keep yt-dlp current"**. Anuvox then fetches yt-dlp from its makers' releases (checked against the checksums they publish) and lets it update itself once a day. YouTube works without it, through the fallback. The yt-dlp from the system warns that it lacks YouTube's "challenge solver" (a separate part, `yt-dlp-ejs`, which the system package does not have and the makers' own builds include), and that some formats may therefore be missing. Whether the makers' build ends the refused formats or makes YouTube faster here is untested: I was not allowed to run it here.

## Measured

| | Result |
| --- | --- |
| Asking yt-dlp what an address is | 2.5 to 2.8 s (YouTube, TED) |
| Fetching the sound alone, 21 minutes of YouTube | 3.7 s in the morning; about 5 s in the evening, after one to three refused formats |
| A stretch cut from the site against the same from the fetched file (YouTube, plain file) | 0 ms apart |
| The same from a stream in parts (TED, HLS) | 2.4 s apart: such sound is fetched first, never cut from the site |
| TED talk into Bengali from its own Bengali subtitles: first dubbed line | **22.7 s** in the afternoon; **26.4 s** in the evening's last build, then no stop |
| The same in the window on the invisible screen | Without a dub: 881 pictures, none lost. Dubbed, four runs of 30 s: the first two end just as the first dubbed line comes (it comes about 26 s after the dub button); the next two 733 and 870 pictures, none lost, the dub heard for 10.4 and 22.5 s |
| archive.org, a film of 1947 in Spanish (one file with picture and sound, no sound alone) | 24 to 55 s per minute cut from the AVI; 9.9 s from its MP4, which is now taken first. Slow: such sites suit "Prepare the whole film" |
| YouTube, first dubbed line into Bengali (stand-in translator, voices and speakers real) | Japanese short film `W1NtnGiXQVo`, three sound formats refused, from its Japanese subtitles: **34.2 s**. Spanish TEDx talk `XUqrvbsTfck`, by listening: **26.8 s**. Japanese TEDx talk `cjtmDEG-B7U`, from its Japanese subtitles: **21.5 s**. Before the evening's changes: 73.7, 39.7 and 66.8 s |
| The same three in the window on the invisible screen, last build, three runs of 30 s each | Played; runs two and three 717/716, 786/898 and 896/882 pictures, **none lost**, 4K AV1 for the short film. The dub heard: short film 3.2 s (made from its English subtitles, the Japanese ones refused with 429), Japanese talk 11.7 and 12.3 s (made by listening, for the same reason). The Spanish talk's 30 s stretches hold no speech (its first words come at 35 s), so its dub rests on the studio's measure above. The player was refused the sound 251 by mpv itself four times in these runs, and each time opened the film again without it |
| Subtitles from YouTube | 8 to 11 s each, now all at once. Three times in the last runs "429 Too Many Requests" for the Japanese ones; that dub then went on from the English subtitles (short film) or by listening (Japanese talk), and stays so (below). Whether fetching them all at once brings the 429 on sooner is untested: there were none earlier in the evening, but many requests had gone out by then |
| Failures, as yt-dlp said them | example.com: "this site is not one that Anuvox can play from"; a Netflix film: "nothing to play was found at this address. Sites that sell films usually protect them (DRM)"; a removed YouTube video: "the video is not there any more" |

The acceptance check of M4 asks for three YouTube videos and one other site, played and dubbed, and a clear message for an unsupported or DRM address. **All of it passes.**

## What works

| Requirement | State |
| --- | --- |
| FR-SRC-002 addresses | Pasted, dropped, on the command line. One film by any of its addresses: `youtu.be/ID`, `watch?v=ID&t=30`, `shorts/ID` and an address that names a list too are one film, with one dub and one place to go on from |
| FR-SRC-003 failures | yt-dlp's reason in plain words, with its own sentence after it: unsupported, DRM, login, not in this country, no connection, too many requests, gone. A site that answers later is tried again; the rest is not |
| FR-SRC-006 yt-dlp current | Built, **off until switched on** (Settings, Advanced). Fetched from the address in the settings, checked against the published checksums, run once before it is used, the one before kept as `yt-dlp.old`; mpv's own way to the internet uses the same yt-dlp. Off because it fetches a program and runs it: the owner decides |
| Refused formats | The studio and `prepare` fetch the sound again without a format the site refused, up to 6 formats; a stopped fetch begins again rather than joining what another format left. The player sees mpv's own "Failed to open" for an address among the formats yt-dlp gave, and opens the film again without that format from where it was, up to 5 times per film while Anuvox runs (also across quality changes); after that a refused sound stays silent. Without this, a refused sound left the picture running silently and the dub waiting |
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

- A dub goes on from the source it began with. When the site still refuses the subtitles ("429 Too Many Requests") after the second ask, that film is dubbed from other subtitles or by listening until "Dub from" chooses again; opening it again asks for the missing ones. Nothing tells the user that the subtitles came later. The second ask was tried only against a local server that refuses once: in seven runs on YouTube on 2026-12-19 no subtitles were refused.
- A site that has only whole films (archive.org) dubs slowly while watching: fetching whole films was ruled out.
- The first dubbed line of the Spanish TEDx talk passed 30 s in one run of three (31.5 s).

## Fixed 2026-12-19

- **The site's answer is used again.** What yt-dlp said when a link was resolved is kept beside the sound (`online/STEM.info.json`, deleted once the sound is there, believed for an hour) and given to the fetch with `--load-info-json`, so neither the first try nor one after a refused format asks the site again: a try now takes 0.6 to 1.0 s instead of 3.4 s. Refused twice that way, the site is asked afresh, since the refusals may belong to that answer.
- **A site that does not name the spoken language** (the Spanish TEDx talk): the language is heard first, then the site's subtitles in it are fetched and read. Subtitles are fetched only in the languages that can be used, so a video with dozens of them is not asked for all; of variants of one language (es, es-419) one is fetched. A choice: where such a site also has English subtitles, the language is heard (about 9 s) before they are read, since subtitles in the spoken language say what is said.
- **Subtitles are fetched one at a time**, in the order they would be read; one the site refuses with "429" is asked for again once (logged), after a pause of 3 s that comes once for all of them. Each takes about half a second.
- **A read from a site gives up after 10 s of silence while a fetch can take over**, and after 60 s where none can (archive.org), so that a dead connection does not hold a piece for ever.
- First dubbed line into Bengali, stand-in translator answering in 5 s, real recognizer, voices and speakers, from the sound formats' refusals onward included: Japanese short film **19.4 s** (was 34.2), from its Japanese subtitles; Spanish TEDx talk **25.9, 28.9 and 31.5 s** in three runs, now from its Spanish subtitles (was 26.8 s by listening; finding the language takes about 9 s of it, as it did when listening); Japanese TEDx talk **18.7 s** (was 21.5). In one run two formats were refused and retried in 0.7 and 0.6 s.
- Lists and channels as a queue, SponsorBlock, logins through a browser, keeping a video, the dub as a separate file for a stream: S items, after M6.
- Windows: yt-dlp comes with the program there (M7).

## Tests

209 automated tests; the 90-step walk through the window passes. `tools/stand-ins/yt-dlp` answers for addresses without asking any site, with picture and sound apart as YouTube gives them, and can refuse a format; the player plays and dubs a film through it, changes quality in place, plays on when a format is refused, and says why an unsupported address fails; the studio dubs one end to end, also with a refused format, and leaves nothing running. A site that never answers gives way to the fetched file within a second, and a stopped fetch is not joined to another format. Real sites were asked only by hand, a few times.
