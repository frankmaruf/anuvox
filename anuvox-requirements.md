# Anuvox: Project Requirements

**Working name:** Anuvox (from "anuvad", translation, plus "vox", voice)
**Folder / crate / binary name:** `anuvox`
**Platform:** Linux first (developed on Kali, KDE Plasma, Wayland), then Windows and macOS from the same code
**Language:** Rust
**Document date:** 2026-12-14
**Status:** Draft v1.5 (v1.4 plus the remaining decisions, delegated by the owner on 2026-12-15, and the 5 to 7 year plan in section 18), written to be built step by step with Claude Code. Measurements behind these decisions: `M0-results.md`

Labels used in this document:

- **Client Requirement:** something the owner asked for directly.
- **Analyst Recommendation:** a design choice proposed here. It can be changed.
- **Assumption:** a gap filled with a reasonable default.
- **Open Question:** needs a decision (collected in section 15).

---

## 1. Purpose

Anuvox is first of all a **complete everyday media player**: it plays local video and audio files and online video URLs, with everything expected of a good player (speed control, audio and subtitle track selection, playlists, resume). On top of that it has one special, **optional** ability: it lets the user **listen to a video in their own language** instead of reading subtitles. It detects the spoken language, translates the speech, and plays a synthesized voice track (a "dub") in English, Hindi or Bengali, in sync with the picture. It also keeps a full transcript, and it has a built-in AI assistant that can use several AI providers, including the user's existing Claude Code installation.

The motivating case: the owner is watching a film that is neither in their native language nor in English, and wants to follow it without the distraction of reading subtitles.

## 2. Goals and non-goals

### 2.1 Goals

| ID | Goal | Source |
| --- | --- | --- |
| G-1 | Play local video and audio files | Client Requirement |
| G-2 | Play online videos from a pasted URL (YouTube and other sites) | Client Requirement |
| G-3 | Detect the source language automatically | Client Requirement |
| G-4 | Dub the speech into English, Hindi or Bengali while watching | Client Requirement |
| G-5 | Provide a transcript (original and translated) | Client Requirement |
| G-6 | No on-screen distraction: listening replaces subtitle reading | Client Requirement |
| G-7 | Built-in AI assistant that works like Claude Code, including access to local files | Client Requirement |
| G-8 | Switch between models and between providers: Anthropic API, Claude Code, OpenAI, DeepSeek, Moonshot | Client Requirement |
| G-9 | Runs well on the owner's Linux machine | Client Requirement |
| G-10 | A full everyday video player for normal playback. Dubbing is optional and the player is complete without it | Client Requirement |
| G-11 | Playback speed control (faster and slower) and selection between multiple audio tracks | Client Requirement |
| G-12 | A polished, stylish, modern interface | Client Requirement |
| G-13 | Future-proof: usable as the main player for the next 5 to 7 years without missing features | Client Requirement |
| G-14 | Builds for Windows and macOS as well as Linux | Client Requirement |
| G-15 | Claude Code profiles are managed in settings: add a profile by its location, switch between profiles | Client Requirement |

### 2.2 Non-goals (version 1)

- **DRM-protected services** (Netflix, Prime Video, Disney+ and similar). These cannot be played by an external player, so they cannot be dubbed. Out of scope permanently unless the content is available as a file.
- **Lip-sync** (altering the video so mouths match the dub).
- **Cloning the original actors' voices.** Version 1 uses stock synthetic voices.
- Mobile (Android, iOS) and TV builds.
- Multi-user accounts, cloud sync, or a hosted backend. Anuvox is a single-user local app.
- Producing and redistributing dubbed files. Export exists for personal use only (see 12.4).

## 2.3 Owner decisions (2026-12-14)

| Decision | Effect on the build |
| --- | --- |
| **Claude is the default AI, through the owner's existing monthly Claude subscription.** | The Claude Code bridge (section 9.3) is the default backend for both translation and the assistant. No API key is needed for the default setup. Other providers remain optional. |
| **Personal project, not for sale.** | **Changed 2026-12-22:** the owner wants it public and free of charge; decided for the owner: GNU GPL, version 3 or later, because Slint's free terms and the mpv in the Windows package are GPL. Still no licence keys, payment, telemetry, accounts or multi-user features. Engines whose licences allow only non-commercial use are acceptable. Polish is aimed at one user on one machine. |
| **Two ways to watch are both wanted:** dub while watching, and "process first, then watch", where a local video gets the dub added as a second audio track. | Both modes are version 1. The second is built first (M1) because it is simpler and has no time pressure. See FR-DUB-010 and FR-CACHE-003. |
| **No preference on where speech processing runs.** | Analyst Recommendation: speech recognition and voice synthesis run **locally and free** by default, so the only AI service used is the Claude subscription. Paid speech engines are an optional upgrade if M0 shows local quality is not good enough, mainly for the Bengali voice. |

| **Claude profile: a second profile is used now. Profiles must be switchable and addable in settings, with nothing hardcoded.** | FR-CC-004 and FR-CC-009. On first use the owner adds the profile location (its folder). |
| **Anuvox must be a real daily video player. Dubbing is optional.** | Section 5.0. The app works fully with no AI configured. The desktop player moves earlier in the plan (M2). |
| **Future-proof for 5 to 7 years, no missing-feature regret** (extended from 3 to 5 years on 2026-12-15). | Analyst Recommendation: nobody can list every feature that will be wanted in five years, so the answer is structural. Anuvox is built on mpv, which already supports nearly every format and playback feature and keeps being updated. Anuvox exposes mpv's full power through an advanced settings escape hatch (FR-PLAY-030), so a feature Anuvox has no button for is still reachable. Section 5.0 lists what gets a proper UI, and section 18 covers what will certainly change in that time. |
| **Windows and macOS builds too.** | Section 8.5 and milestone M7. Every technology choice must be cross-platform from the start. Linux is built and tested first. |
| **GUI toolkit: Slint** (decided after spike S-1). | Section 8.3. The interface is written in Slint markup with Rust behind it, keeping constraint 12.1 (Rust for all application code). Before M2 interface work, a short follow-up spike must remove a one-off frame drop at file start, check behaviour after seeks, and run the embedded player on the owner's Windows machine. If that fails, Qt Quick is the fallback. |
| **Name: Anuvox** (kept). | Folder, crate and binary names stay `anuvox`. |

**Important fact behind the speech-processing row:** Claude works with text. It cannot listen to a video's audio and it cannot produce a voice. So "send the video to Claude" is not possible as one step. The default chain is therefore: local speech recognition turns the audio into text, **Claude translates the text**, a local voice engine speaks the translation.

## 3. The central design constraint: "real time" means look-ahead

**Analyst Recommendation, and the most important idea in this document.**

True zero-delay dubbing is impossible for any system: a sentence has to be heard to its end before it can be translated, and then the translated voice has to be generated. For a film, though, zero delay is not needed, because a file or an online video is **seekable**. Anuvox can read the audio **ahead of what the user is watching**.

So the pipeline works like this:

1. When playback starts, Anuvox extracts audio starting at the current position and runs ahead of the playhead.
2. Each stretch of speech is transcribed, translated and synthesized before the playhead reaches it.
3. The finished dub segments are scheduled against the video clock, so the dubbed line is heard at the moment the original line is spoken.
4. The user waits a short **startup buffer** once (and after a seek to an unprocessed position). After that, playback is continuous.

True live streams (which cannot be read ahead) are handled later by playing the stream with a fixed delay (see milestone M8).

### 3.1 Target machine (measured 2026-12-14)

| Item | Value | Consequence |
| --- | --- | --- |
| CPU | 16 threads | Local speech recognition is feasible, speed to be measured |
| GPU | AMD Radeon 780M integrated (Vulkan 1.4 via RADV), no NVIDIA card | No CUDA. GPU acceleration only through Vulkan, to be proven in a spike |
| RAM | 14 GB total, about 6 GB free in normal use | Large local models compete with the desktop for memory |
| Disk | Home (`/`): 48 GB free. Project disk `/mnt/data`: 95% full, 17 GB free | Cache, models and database default to the home disk. Model downloads and the dub cache still need a size budget |
| Session | KDE Plasma on Wayland, PipeWire audio | Video embedding and audio routing must be tested on Wayland |
| Installed | Rust 1.94, ffmpeg 9, mpv 0.42, yt-dlp 2026.12.06, Claude Code 2.1.346 | Reuse these instead of rewriting them |

**Conclusion:** on this hardware, fully local dubbing with good Hindi and Bengali voices at film speed is not guaranteed. Version 1 therefore supports **both cloud and local engines for every stage**, defaults to whichever combination passes the benchmark in milestone M0, and never assumes a single vendor.

## 4. Users and usage

Single user, the owner of the machine. No login and no roles. The assistant's access to files is controlled by a permission model (section 9.4), not by user roles.

Primary scenarios:

1. **Local film.** Open a file, pick "Bengali", press play, wait a few seconds, watch with a Bengali voice track.
2. **Online video.** Paste a YouTube URL, same experience.
3. **Audio only.** A podcast or lecture file or URL, dubbed the same way, with the transcript as the main visual.
4. **Review.** Open the transcript panel, search it, click a line to jump there, export it.
5. **Ask.** "What did he mean by that?", "Summarise the last ten minutes", "Find the subtitle file for this film in my Downloads folder".

## 5. Functional requirements

Priority: **M** = must have for version 1, **S** = should have, **L** = later.

### 5.0 Everyday player (works with no AI at all)

**Principle:** opening a file and pressing play must feel like a normal, fast, good-looking video player. Nothing about dubbing or AI is asked, loaded or shown until the user turns it on.

| ID | Requirement | Pri |
| --- | --- | --- |
| FR-PLAY-010 | **Dubbing is off by default** for a newly opened item and is switched on with one button or key. The choice is remembered per item, and a global "always dub foreign-language media into X" option exists for those who want it. **Decided for the owner (M2):** dubbing is never *made* unless asked for. A dub that was prepared on purpose plays by itself until the owner switches it off for that item, and subtitles then stay off until asked for. | M |
| FR-PLAY-011 | The app starts and plays media with no AI provider, no engines and no models installed. First run does not require any AI setup. | M |
| FR-PLAY-012 | **Playback speed** from 0.25x to 4x, in small steps by key and by a menu with presets, with pitch correction so voices do not sound high or low. One key resets to 1.0x. Speed is optionally remembered per item. | M |
| FR-PLAY-013 | **Audio track menu** listing every track in the media with language, title, codec and channel layout, plus any Anuvox dub tracks. One key cycles tracks. External audio files can be added. | M |
| FR-PLAY-014 | **Subtitle track menu**: embedded tracks, external files (auto-loaded when names match, or added by dialog or drag and drop), off. Adjustable delay, size, position and style. | M |
| FR-PLAY-015 | Preferred audio and subtitle languages in settings, applied automatically when a file has several tracks. | M |
| FR-PLAY-016 | Audio delay adjustment (for files with audio out of sync). | M |
| FR-PLAY-017 | Chapters: markers on the seek bar, chapter list, next and previous chapter keys. | M |
| FR-PLAY-018 | Playlist and queue: add several files or a folder, reorder, shuffle, repeat one or all, and automatically continue with the next file in the same folder (for series). | M |
| FR-PLAY-019 | Resume where playback stopped, per item, and a watch history that can be cleared or disabled. | M |
| FR-PLAY-020 | Frame-by-frame stepping, screenshot to file and clipboard (with or without subtitles). | M |
| FR-PLAY-021 | Audio output device selection, and volume boost above 100%. **Changed 2026-12-18:** the volume stops at 100 %; louder is the sound booster in the Sound menu, 100 % to 400 % (+18 dB, as loud as mpv's own 200 % was), with a limiter, since mpv's own boost clipped. Kept per output. | M |
| FR-PLAY-022 | Screen sleep and screensaver are inhibited during playback. | M |
| FR-PLAY-023 | Every shortcut is customizable. Mouse: double-click for fullscreen, wheel for volume or seek (configurable), right-click context menu. | M |
| FR-PLAY-024 | For URLs: choose stream quality (for example 1080p, 720p, audio only) with a default in settings. Network streams that mpv supports (HLS, DASH, RTSP, direct HTTP) also play. | M |
| FR-PLAY-025 | All formats and codecs the installed mpv/ffmpeg supports play, including 4K and 8K, HDR (with tone mapping on normal screens), AV1, HEVC, VP9 and lossless audio. Anuvox adds no format limits of its own. | M |
| FR-PLAY-026 | Seek bar hover preview thumbnails. **Built 2026-12-22** for files, not for films from the internet: a picture of the nearest key frame, made by ffmpeg when it is pointed at and kept in memory only. | S |
| FR-PLAY-027 | A-B loop, and loop the current file. **Built 2026-12-22:** "Repeat a part" under More and on `l`, marked on the seek bar, gone with the film. Repeating the whole file is the queue's Repeat. | S |
| FR-PLAY-028 | Video adjustments: aspect ratio, zoom and pan, rotate, flip, deinterlace, brightness, contrast, saturation, gamma. **Built 2026-12-27:** brightness, contrast, colour, shadows, no black bars and old recordings, in Settings, Picture. | S |
| FR-PLAY-029 | Audio tools: loudness normalization ("night mode" that evens out quiet speech and loud action), equalizer with presets. **Built 2026-12-27:** even loudness, bass and treble (Settings, Sound), for the film's sound only. **Decided for the owner:** two tone controls instead of an equalizer with presets. | S |
| FR-PLAY-030 | **Advanced escape hatch.** A settings page for raw mpv options, and support for the user's own mpv configuration, scripts and shaders (for example upscaling shaders). This is the main future-proofing measure: any mpv capability stays reachable even without an Anuvox button. | S |
| FR-PLAY-031 | Mini player: a small always-on-top window (picture-in-picture) for watching while working. **Built 2026-12-27, asked by the owner,** with a pin that keeps the normal window on top. Under Wayland only KDE lets a program do that (through a script for its window manager); elsewhere the user is told how. | S |
| FR-PLAY-032 | System media integration: media keys, and the desktop's "now playing" controls (MPRIS on Linux, System Media Transport Controls on Windows, Now Playing on macOS). **Built for Linux 2026-12-22** (MPRIS); Windows and macOS with their builds. | S |
| FR-PLAY-033 | A second subtitle track shown at the same time (for language learning). | S |
| FR-PLAY-034 | Sleep timer, and "when playback ends: do nothing / close / suspend". **Built 2026-12-22:** pauses after 15 to 120 minutes, or stops when the film ends. **Decided for the owner:** it does not suspend the computer; paused, Anuvox no longer keeps the screen on, and the desktop's own power settings do the rest. | S |
| FR-PLAY-035 | Register as a handler for media file types and offer to become the default player. Single-instance behaviour: opening a file from the file manager uses the running window or a new one, as configured. **Changed 2026-12-28, at the owner's request:** while a film plays, one opened elsewhere gets a window of its own; replacing it is the choice in the settings. **Decided for the owner:** a window without a film is used first, both films go on playing, and Ctrl+O, a pasted link and a dropped file still open in the window they are given to. | S |
| FR-PLAY-036 | Light and dark themes with an accent colour, following the system by default. | S |
| FR-PLAY-037 | Settings export and import, so a setup can move to another machine or operating system. | S |
| FR-PLAY-038 | Update check for Anuvox itself and a notice when yt-dlp is outdated. | S |
| FR-PLAY-044 | **Complete codec coverage.** Builds that bundle ffmpeg (Windows, macOS) include the full decoder set, in particular the audio formats that often fail in other players: AC-3, E-AC-3, DTS and DTS-HD, TrueHD, AAC variants, Opus, FLAC. On Linux, a missing decoder in the system ffmpeg is reported by name. A file with an unsupported track never fails silently: the video still plays and the message says which track could not be decoded. | M |
| FR-PLAY-045 | Bookmarks: mark positions in a file with an optional note, list them, jump to them. Stored per item. | S |
| FR-PLAY-046 | Gestures on touchpads and touch screens: two-finger horizontal swipe to seek, vertical to change volume, pinch to zoom, double-tap left or right side to jump back or forward. Configurable and can be turned off. | S |
| FR-PLAY-047 | Decoder switch: hardware or software decoding changed from the menu during playback without restarting the file, with the active decoder shown in a "stats" overlay (codec, resolution, frame rate, dropped frames, decoder). Automatic fallback to software decoding if hardware decoding fails. | M |
| FR-PLAY-039 | Online subtitle search and download. Also feeds the dub: good subtitles are a better source than speech recognition (FR-ASR-005). | S |
| FR-PLAY-040 | Media library view of chosen folders with posters and watched state, and a search across everything ever watched, including what was said (transcripts). | S |
| FR-PLAY-041 | **Send to a TV** (Chromecast, DLNA), with the dub as the sound, and browsing network shares and DLNA servers inside the app. | S |
| FR-PLAY-042 | Audio passthrough to a receiver (Dolby, DTS), DVD and Blu-ray discs without DRM. | L |
| FR-PLAY-043 | Plugin or scripting interface of Anuvox's own, as one of the users of the control interface (FR-FUT-004). | S |
| FR-PLAY-048 | **Memory per audio output:** delay, volume and device settings are remembered for each output, so a Bluetooth headset and the speakers each stay in sync. | M |
| FR-PLAY-049 | The queue, positions, tracks and window are saved all the time and restored after closing or a crash. | M |
| FR-PLAY-059 | **Line at the top** (asked by the owner 2026-12-22): while the controls are hidden, a thin line at the very top of the film shows how much is played and how much is left. A switch in Settings, Playback; on by default. Built 2026-12-22. | M |
| FR-PLAY-061 | Every section of the settings can be reset, and all together with a way back (asked by the owner 2026-12-26). Accounts, providers and keys stay. **Built 2026-12-27.** | M |
| FR-PLAY-062 | **Subtitles make room for the controls** (asked by the owner 2026-12-27): while the controls are shown, subtitles stand above them, and go back when they are hidden. **Built 2026-12-27.** **Decided for the owner:** subtitles set higher than that already stay where they are, and saved pictures have them in their usual place. | M |
| FR-PLAY-063 | **Nothing stays lit under a mouse that is no longer there** (reported by the owner 2026-12-28): when the window changes its size, as from the small player or into full screen, buttons let go of the mouse until it moves, and the controls hide as usual. **Built 2026-12-28.** | M |
| FR-PLAY-060 | The film plays on while the settings are open (the owner reported the pause 2026-12-22). A switch in Settings, Playback brings the pause back; off by default. Built 2026-12-22. | M |
| FR-PLAY-050 | Skip intro, recap and credits: from chapters, or marked once and then recognized in every episode of the series. | S |
| FR-PLAY-051 | Skip or speed through silence, for lectures, talks and podcasts. | S |
| FR-PLAY-052 | Save a part (A to B) as its own file without re-encoding, or as a short clip or GIF, with the original or the dubbed sound. | S |
| FR-PLAY-053 | Clear speech: lifts voices over music and effects, for quiet dialogue. **Built 2026-12-18, at the owner's request** (Sound menu, kept per output): voices in the middle lifted, bass calmed, any sound made stereo first (so a surround output gets stereo while it is on). Whether it sounds better is the owner's ears. | S |
| FR-PLAY-054 | Picture enhancement with simple on and off choices: sharper upscaling of old or small videos, smoother motion, less banding, HDR and Dolby Vision output where the system supports it. Off by default. **Built 2026-12-28, at the owner's request:** Off, Light (sharper upscaling, less banding) and Strong (also less noise, crisper edges), from a button over the film, a key and the settings, for all films, with a comparison while a button or key is held. **Decided for the owner:** it steps down for a film that keeps losing pictures; mpv options and shaders of the user's own stay; pictures saved in the window are not enhanced (with `anuvox play` mpv draws them as they are shown); no AI upscaling, which would take hours and much disk for a film. **Not built:** smoother motion, HDR and Dolby Vision output. | S |
| FR-PLAY-055 | Music mode: small window with cover art, playback without gaps, lyrics. | S |
| FR-PLAY-056 | Phone as remote control: a page served by Anuvox on the home network, opened with a QR code. No phone app needed. Off by default, paired with a code. | S |
| FR-PLAY-057 | Private session: nothing is remembered. | S |
| FR-PLAY-058 | Watching together with someone elsewhere, tracking services (Trakt and similar), 360 degree video. | L |

### 5.1 Media sources and playback

| ID | Requirement | Pri |
| --- | --- | --- |
| FR-SRC-001 | Open a local media file through a file dialog, drag and drop, or a command-line argument (`anuvox <path-or-url>`). Any format ffmpeg/mpv can decode is accepted. | M |
| FR-SRC-002 | Open a URL pasted into an address field or passed on the command line. Resolution is delegated to yt-dlp, so any site yt-dlp supports is in scope. | M |
| FR-SRC-003 | If a URL cannot be resolved (unsupported site, DRM, geo-block, login needed), show the yt-dlp reason in plain words and suggest updating yt-dlp. Never fail silently. | M |
| FR-SRC-004 | Detect on startup whether mpv, ffmpeg and yt-dlp are present and recent enough. Show a clear setup message naming the missing tool. | M |
| FR-SRC-005 | Recent items list with resume position per item. | S |
| FR-SRC-006 | yt-dlp is kept up to date by Anuvox itself, independent of Anuvox releases and of the system's package. Sites change every few weeks, so an old copy stops working. **Built in M4 (2026-12-18), off until the owner switches it on**, since it fetches a program and runs it; checked against the checksums its makers publish. | M |
| FR-SRC-007 | Online playlists and channels open as a queue. Sponsored segments can be skipped (SponsorBlock). | S |
| FR-SRC-008 | Keep an online video for offline viewing, for personal use and where the site allows it. | S |
| FR-SRC-009 | Sites that need a login use the login of a chosen browser. Proxy setting. | S |
| FR-PLAY-001 | Standard controls: play, pause, seek bar, plus and minus 10 seconds (step configurable), volume, mute, fullscreen, playback speed. | M |
| FR-PLAY-002 | Keyboard shortcuts for all controls in FR-PLAY-001, using mpv's familiar defaults where possible. | M |
| FR-PLAY-003 | A three-way audio mode switch, reachable with one key: **Dub** (the original almost disappears while a line speaks, 15 %), **Mixed** (the actors stay clearly audible under the dub, 45 %), **Original**. Between lines the original is always at full level. | M |
| FR-PLAY-004 | Hardware video decoding (VA-API) when available, software decoding otherwise. | S |
| FR-PLAY-005 | Playback speed other than 1.0x keeps the dub in sync (the dub is time-stretched with the video). Until that is built, changing speed while dubbing shows a notice and switches to original audio. Speed control itself (FR-PLAY-012) always works for normal playback. | S |

### 5.2 Language detection and transcription

| ID | Requirement | Pri |
| --- | --- | --- |
| FR-ASR-001 | Detect the spoken language automatically from the first speech in the media and show it to the user. | M |
| FR-ASR-002 | Allow the user to override the detected language manually. | M |
| FR-ASR-003 | Produce a transcript in the original language with start and end timestamps per segment. | M |
| FR-ASR-004 | Skip non-speech (music, silence, effects) using voice activity detection so that no dub is generated for it. | M |
| FR-ASR-005 | If the media already has subtitles (embedded track, sidecar `.srt`/`.vtt`/`.ass`, or subtitles offered by the site), offer to use them as the source text instead of speech recognition. This is faster, cheaper and usually more accurate. | M |
| FR-ASR-006 | Handle a change of language inside one media item (re-detect when recognition confidence drops). | L |
| FR-ASR-007 | Tell speakers apart (speaker A, speaker B), with a guess of male or female and age group. Needed for FR-DUB-008. The data format holds a speaker per line since M1. | M |
| FR-ASR-008 | Subtitles used as source are checked against the detected speech and shifted or stretched when they are out of sync. **Built in M3 (2026-12-18):** subtitles in the dub's language come first and are spoken as written, then the spoken language, then English; those that fit nowhere, or belong to another cut, are refused and the film is listened to (M3-progress.md). | M |
| FR-ASR-009 | **Make subtitles** (asked by the owner 2026-12-26): written subtitles for a film in English, Hindi or Bengali, by listening and translating, listed among its subtitles as they come. **Built 2026-12-27.** **Decided for the owner:** they lie in Anuvox's own folder, since a film file is never changed; a copy of the film with them inside can be saved. They share transcripts and translations with dubs. When a dub is being watched, subtitles go first and the dub goes on afterwards. | M |

### 5.3 Translation

| ID | Requirement | Pri |
| --- | --- | --- |
| FR-TR-001 | Translate each segment into the chosen target language: English, Hindi or Bengali. | M |
| FR-TR-002 | If the source language equals the target language, do not dub. Play the original and say why. | M |
| FR-TR-003 | Translate with context: the translator receives the preceding lines and a running list of names and recurring terms, so that names and tone stay consistent through the film. | M |
| FR-TR-004 | Translate for speaking, not for reading: the instruction to the model asks for natural spoken phrasing that fits within the time of the original line (see FR-DUB-003). | M |
| FR-TR-005 | The target language can be changed during playback. Already-recognized text is re-translated, not re-recognized. | S |
| FR-TR-006 | The target language list is data-driven, so more languages can be added without code changes where the engines support them. | S |
| FR-TR-007 | User glossary: fixed translations for chosen words or names. | S |
| FR-TR-008 | Any language the engines support can be a target, not only the first three. | S |

### 5.4 Dubbing (speech synthesis, timing and mixing)

| ID | Requirement | Pri |
| --- | --- | --- |
| FR-DUB-001 | Synthesize each translated segment as speech in the target language. | M |
| FR-DUB-002 | Start each dub segment at the start time of the original line, within the tolerance in NFR-SYNC-001. | M |
| FR-DUB-003 | Fit each dub segment into its time slot. Order of measures: (1) ask for a translation that fits the duration, (2) raise the speaking rate up to a configurable cap (default 1.25x), (3) let the line run into following silence if there is any, (4) request a shorter re-translation. A line is never cut off mid-word. | M |
| FR-DUB-004 | While a dub segment is speaking, lower ("duck") the original audio to a configurable level (default about 15%). Between lines, the original returns to full level so music and effects are heard. | M |
| FR-DUB-005 | Voice choice per target language in settings, with a preview button. | M |
| FR-DUB-006 | If the pipeline falls behind the playhead, behaviour is configurable: **wait** (pause and buffer, default) or **keep playing** (original audio until the dub catches up). In both cases a small unobtrusive indicator shows the state. | M |
| FR-DUB-007 | Seeking: if the target position is cached, the dub resumes immediately. If not, the pipeline restarts at the new position with the startup buffer. | M |
| FR-DUB-008 | Different voices for different speakers: at least matching male, female and child. A speaker keeps the same voice for the whole film. | M |
| FR-DUB-009 | Remove the original voices but keep music and effects (source separation) instead of ducking everything. | S |
| FR-DUB-010 | **Dub as a second audio track.** For a local video, the finished dub can be written into a copy of the file as an additional audio track, labelled with its language (for example "Bengali (Anuvox dub)"), with video and existing tracks copied without re-encoding. The result plays in any player, where the user picks the track from the audio menu. The track contains the mixed result (dub over ducked original), so it sounds the same as in Anuvox. Options: write a new file next to the original (default, as `.mkv`), or write only a separate audio file. The original file is never modified or overwritten. | M |
| FR-DUB-011 | The same for URL sources: save the dub as a separate audio file that Anuvox, or mpv with an external audio file, plays alongside the stream. The video itself is not downloaded for this. | S |
| FR-DUB-012 | Prepare whole folders and series as a queue, which continues after a restart and can wait until the computer is idle or on mains power. | S |
| FR-DUB-013 | A series shares its memory: names, terms and the voice of each character stay the same in every episode. | S |
| FR-DUB-014 | **Dubs are versions.** Making one with a newer engine or voice keeps the old one; they can be compared, chosen and deleted. The storage for this exists since M1. | M |

### 5.5 Transcript

| ID | Requirement | Pri |
| --- | --- | --- |
| FR-TS-001 | A transcript panel showing original and translated text side by side with timestamps. **It is hidden by default** and lives beside the video, never on top of it. | M |
| FR-TS-002 | The current line is highlighted and the panel follows playback. Clicking a line seeks to it. | M |
| FR-TS-003 | Export the transcript as SRT, VTT, plain text and Markdown, for original, translation, or both. | M |
| FR-TS-004 | Search inside the transcript. | S |
| FR-TS-005 | On-screen subtitles are available as an option but are **off by default**, because the product's purpose is to avoid reading. | S |
| FR-TS-006 | Correct a transcript or translation line by hand. The dub for that line is regenerated. | S |

### 5.6 Caching and offline processing

| ID | Requirement | Pri |
| --- | --- | --- |
| FR-CACHE-001 | Cache transcript, translation and dub audio per media item, so that a second viewing or a seek backwards costs nothing and starts instantly. The cache key covers the media identity and every setting that changes the result (engines, models, target language, voice). | M |
| FR-CACHE-002 | A cache size limit in settings (default 5 GB), with least-recently-used eviction and a "clear cache" button. **Extended 2026-12-27, asked by the owner:** Settings, Storage shows every kind of thing that is kept, its size and folder, and clears each alone or all. Never touched by it: films, models, programs, settings, keys. The open film's dub stays. | M |
| FR-CACHE-003 | "Prepare in advance": process a whole file or URL in the background or from the command line (`anuvox prepare <path-or-url> --to bn`) so it can be watched later with no waiting, with progress and an estimated time remaining. A notification is shown when it finishes. This makes slower but better local engines practical, and it is the mode that feeds FR-DUB-010. | M |

## 6. Processing pipeline

```mermaid
flowchart LR
    SRC[File or URL] --> RES[Resolve: yt-dlp for URLs]
    RES --> PLAY[mpv: video + original audio]
    RES --> EXT[ffmpeg: extract audio ahead of playhead]
    EXT --> VAD[Voice activity detection + segmenting]
    VAD --> ASR[ASR engine: text + timestamps + language]
    ASR --> TR[Translation engine]
    TR --> TTS[TTS engine]
    TTS --> FIT[Time fitting]
    FIT --> CACHE[(Segment cache)]
    CACHE --> SCHED[Sync scheduler]
    PLAY -- playback clock --> SCHED
    SCHED --> MIX[Dub audio out + ducking of original]
    ASR --> TSP[Transcript panel]
    TR --> TSP
```

Rules for the pipeline:

- **FR-PIPE-001 (M):** Stages are connected by bounded queues and run concurrently. A slow stage slows the stages before it instead of exhausting memory.
- **FR-PIPE-002 (M):** The pipeline keeps a look-ahead window in front of the playhead (default target: 90 seconds of finished dub) and idles when the window is full, so that money and CPU are not spent on media the user never watches. **Decided 2026-12-18:** five minutes. With local recognition and voice a talkative scene needs nearly the whole power of the machine, and a short window lets one such scene stop the film; what is made ahead is kept, so little is lost by a jump.
- **FR-PIPE-003 (M):** A seek, a target language change or an engine change cancels in-flight work that is no longer needed.
- **FR-PIPE-004 (M):** Every stage failure is handled per segment: retry with backoff, then fall back (for example, play the original audio for that line) and record the error. One failed line never stops the film.
- **FR-PIPE-006 (M):** Translation requests are batched: many transcript lines per request, returned as structured data keyed by line ID. This is required for the Claude Code backend, where each call has startup overhead and the subscription has usage limits. Look-ahead mode uses small batches (for example the next 60 to 90 seconds of speech), prepare mode uses large ones.
- **FR-PIPE-005 (set aside):** Translating directly to English inside speech recognition. Compared in M0: the two-step path was better, so English works like the other languages.

## 7. Pluggable engines

There are **three separate engine roles for dubbing, plus the assistant**. Each role is a Rust trait with several implementations, chosen in settings. This matters because the providers the owner listed for the assistant are mostly *text* providers. Translation can use them. Speech recognition and speech synthesis need different engines.

| Role | What it does | Cloud candidates | Local candidates |
| --- | --- | --- | --- |
| ASR | Speech to timed text, language detection | OpenAI transcription API, Deepgram, Soniox, Sarvam (Indic focus), DeepSeek ASR (documented limit of 120 s per request, so chunking is required) | Whisper family through whisper.cpp (Vulkan build to be tested on the 780M) or a CTranslate2 build |
| Translation | Text to text | Anthropic API, OpenAI, DeepSeek, Moonshot (all through the provider layer in section 9), Claude Code | A local LLM through an OpenAI-compatible local server such as Ollama or llama.cpp |
| TTS | Text to speech in en / hi / bn | OpenAI TTS, ElevenLabs, Google Cloud TTS, Azure Speech, Sarvam, DeepSeek TTS | Piper, Meta MMS-TTS, AI4Bharat Indic-TTS / Indic Parler-TTS (reported slow on CPU) |
| Assistant | Chat with tools | See section 9 | Local LLM as above |

**Important:** every name in this table is a *candidate to evaluate*, not a decision. In particular, **which engines produce a good Bengali voice, and which Hindi and Bengali voices exist in each engine, has not been verified** and vendor pages are marketing. Bengali voice quality is expected to be the tightest constraint in the whole project. Milestone M0 exists to settle this with measurements on the owner's machine and ears.

Requirements:

| ID | Requirement | Pri |
| --- | --- | --- |
| FR-ENG-001 | ASR, translation and TTS engines are selected independently in settings. | M |
| FR-ENG-002 | Each engine declares its capabilities (languages, streaming or batch, maximum chunk length, timestamps, cost unit) and the UI only offers valid combinations for the chosen target language. | M |
| FR-ENG-003 | The default combination is: local ASR, Claude (through the Claude Code bridge) for translation, local TTS. It must work for English, Hindi and Bengali. If M0 finds no acceptable local voice for a language, a cloud TTS engine is offered for that language and the cost is shown. | M |
| FR-ENG-004 | A "test engines" button that runs a 10 second sample through the chosen combination and reports latency and errors. | S |
| FR-ENG-005 | Running cost meter: estimated cost of the current session and per hour of media for paid engines, with an optional spending cap per session that pauses dubbing when reached. | S |
| FR-ENG-006 | Local models are downloaded on demand with size shown beforehand, stored in one models directory, and removable from settings. | M |

## 8. Architecture

**Analyst Recommendation.** The details below are a starting point. Items marked "spike" must be proven before they are relied on.

### 8.1 Components

A Cargo workspace:

| Crate | Responsibility |
| --- | --- |
| `anuvox-core` | Pipeline, scheduler, cache, engine traits, configuration. No UI code. |
| `anuvox-engines` | ASR, translation and TTS implementations behind feature flags. |
| `anuvox-llm` | Provider layer for chat models and the Claude Code bridge (section 9). |
| `anuvox-player` | mpv control, playback clock, audio output and ducking. |
| `anuvox-cli` | Headless commands: `play`, `prepare`, `transcribe`, `engines test`. Built first. |
| `anuvox-app` | The desktop GUI. |

The asynchronous runtime is Tokio. HTTP uses `reqwest` with streaming.

### 8.2 Player and audio

- **Reuse mpv** for decoding, rendering, hardware acceleration, seeking and URL playback (mpv already integrates with yt-dlp). Do not write a video player.
- **Stage 1 (certain to work):** run mpv as a child process in its own window and control it over its JSON IPC socket (`--input-ipc-server`). The Anuvox window sits beside it as the control, transcript and assistant surface.
- **Stage 2 (spike S-1):** embed the video inside the Anuvox window through libmpv's render API. Embedding under Wayland is the known risk. Stage 1 stays as the fallback.
- **Dub audio path (spike S-2):** Anuvox plays the dub through its own PipeWire output stream and schedules segments against mpv's reported playback time. Ducking is done by changing mpv's volume around each segment. The alternative to compare is feeding the dub into mpv as a second audio input and mixing inside mpv with an audio filter graph, which gives sample-accurate sync but is harder to feed incrementally.

### 8.3 GUI toolkit (spike S-1)

**Owner decision (2026-12-14): Slint.** Evidence in `M0-results.md`, section S-1.

- Slint renders with its femtovg OpenGL renderer. mpv draws each frame into an OpenGL texture through libmpv's render API (`libmpv2-sys`, with `MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME = 0` and the Wayland display passed for zero-copy VA-API), and Slint shows it with `BorrowedOpenGLTextureBuilder`. Proven in the spike: correct Bengali and Devanagari shaping, 4K HEVC with hardware decoding, 60 Hz interface, zero dropped frames in steady playback, ASR on the same GPU without effect on playback.
- The glass surfaces sample a blurred copy of the video texture, which Anuvox owns, so a proper blur shader is written in the GL step (the spike used a simple downscale blur).
- **Gate before M2 interface work** (follow-up spike): remove the one-off drop of 4 to 8 frames at file start, check that seeks do not cause the same, and run the embedded player on the owner's Windows machine (libmpv needs OpenGL or Direct3D 11 there).
- **Decided 2026-12-15:** the window is started on Linux before the Windows result is in. Everything that touches Slint stays in one crate, `anuvox-app`. A bad Windows result then costs the drawing code (ANGLE or Direct3D), or at worst that one crate, and nothing of the player, the dubs or the stored data.
- **Fallback:** Qt Quick (it started without drops and has built-in blur effects), at the cost of QML views and a small C++ mpv item, which would break constraint 12.1.
- Eliminated in S-1: iced (no OpenGL path for mpv), Tauri (a webview cannot host the video surface on Wayland), egui (weak for a designed, animated interface).

### 8.4 Data and storage

| What | Where |
| --- | --- |
| Settings | `~/.config/anuvox/config.toml` |
| Library, sessions, transcripts, cache index | SQLite at `~/.local/share/anuvox/anuvox.db` |
| Dub audio segments (Opus), extracted audio chunks | `~/.cache/anuvox/` |
| Local models | `~/.local/share/anuvox/models/` (path configurable, because of disk space) |
| API keys | System keyring through the Secret Service API (KWallet on KDE). Never in the config file. |

Main entities: `media` (identity hash, path or URL, duration, detected language), `segment` (media, start, end, source text, confidence, speaker), `translation` (segment, target language, engine, text), `dub_clip` (translation, voice, engine, file, duration, fit method), `chat_session` and `chat_message` (provider, model, linked media).

### 8.5 Cross-platform (G-14)

Linux is built first. Windows and macOS follow from the same code (M7). To keep that cheap, these rules apply **from the first line of code**:

| Area | Rule |
| --- | --- |
| Video | libmpv on all three systems. The render path is abstracted because the graphics API differs (OpenGL or Vulkan on Linux, Direct3D on Windows, Metal or OpenGL on macOS). |
| GUI toolkit | Must support Linux, Windows and macOS. This is now a hard criterion for spike S-1. |
| Audio output | A cross-platform audio library (PipeWire/PulseAudio on Linux, WASAPI on Windows, CoreAudio on macOS). No direct PipeWire calls in application code. |
| Paths | Config, data and cache locations come from each system's standard directories, never hardcoded. Section 8.4 shows the Linux values. |
| Secrets | A cross-platform keyring library: Secret Service on Linux, Credential Manager on Windows, Keychain on macOS. |
| External tools | mpv library, ffmpeg and yt-dlp are found on the system on Linux, and **bundled with the app** on Windows and macOS, where users do not normally have them. |
| Child processes | Claude Code is started through one abstraction that handles Windows differences (executable names, path and quoting rules). |
| System integration | Media keys, sleep inhibition, file associations and single-instance each sit behind a small per-system module. |
| Local engines | GPU acceleration differs per system (Vulkan, Direct3D, Metal). CPU must always work. |
| Build | Continuous integration builds and runs the tests on all three systems from M2 onward, so cross-platform breakage is caught on the day it happens, even though only Linux is used daily. |
| Packaging | Linux: AppImage or Flatpak plus a `.deb`. Windows: installer. macOS: `.app` in a `.dmg`, both Intel and Apple Silicon. |

**Constraint:** the app is not for sale, so no paid code-signing certificates are assumed. Unsigned builds show a one-time security warning on Windows and need an explicit "open anyway" on macOS. This is acceptable for personal use.

**Testing reality:** the owner has a Windows machine and will test Windows builds by hand, so every milestone from M2 on produces a downloadable Windows build with a short test checklist. **No Mac is available.** The macOS build is produced and its automated tests run in continuous integration, but it is labelled **unverified** until someone tests it on a real Mac. Video, audio and the feel of the interface cannot be confirmed by automated builds.

## 9. AI assistant and provider switching

### 9.1 What the assistant is for

**Built in M5 (2026-12-19); the Claude Code backend tried with the real program, a provider with a key not yet; translation through a provider (FR-AI-006) built with stand-ins:** see M5-progress.md. Claude Code supported from 2.1.348 to 2.1.353.

A chat panel inside Anuvox, hidden by default like the transcript. It knows what is being watched: the transcript so far, the current position, and the media title. Example uses are in section 4.

| ID | Requirement | Pri |
| --- | --- | --- |
| FR-AI-001 | Chat panel with streaming replies, stop button, and conversation history per media item. | M |
| FR-AI-002 | The assistant can read the current transcript (original and translated) and the playback position. | M |
| FR-AI-003 | The assistant can control the player through tools: seek to a time, pause, change target language, export the transcript. | S |
| FR-AI-004 | Provider and model can be switched from a selector in the chat panel at any time. The conversation continues with the new model (text history is carried over, provider-specific state is not). | M |
| FR-AI-005 | Model lists are fetched from each provider's model listing endpoint where one exists, with a manual "custom model ID" field. No hardcoded list that goes stale. | M |
| FR-AI-006 | The translation role (section 7) can use any configured provider and model, independently of the assistant's current choice. | M |
| FR-AI-007 | Token usage and estimated cost shown per conversation. | S |

### 9.2 Provider backends

| Backend | How | Notes |
| --- | --- | --- |
| **Anthropic API** | Direct HTTPS to the Messages API with streaming. ~~There is no official Rust SDK, so this is a small hand-written client.~~ **Changed 2026-12-18:** Anthropic now publishes an official Rust SDK (`anthropic` 0.2, public beta); Anuvox uses it behind its own backend interface. | Current model IDs include `claude-fable-5-2`, `claude-opus-5-5`, `claude-sonnet-5-5`, `claude-haiku-5-5`. Request rules differ per model (for example, recent models reject sampling parameters and fixed thinking budgets), so the client must build requests per model from documented rules and must handle the `refusal` stop reason. Follow the official docs at build time. |
| **OpenAI** | OpenAI API | Also serves as the reference shape for the compatible providers below. |
| **DeepSeek** | OpenAI-compatible chat API, base URL `https://api.deepseek.com` | Its speech endpoints are separate, non-OpenAI routes. |
| **Moonshot (Kimi)** | OpenAI-compatible chat API | Base URL to be confirmed from Moonshot's own documentation. No hosted speech API was found. |
| **Custom OpenAI-compatible** | User supplies base URL, key and model | Covers OpenRouter, local Ollama or llama.cpp servers, and future providers without code changes. |
| **Claude Code** | Run the installed `claude` program headless as a child process (section 9.3) | Uses the owner's existing Claude Code login and its tools. No API key needed. |

- **FR-LLM-001 (M):** One internal trait for chat backends: streaming text, tool calls, usage reporting, cancellation.
- **FR-LLM-002 (M):** One generic OpenAI-compatible implementation, configured by data (base URL, key, quirks), covers OpenAI, DeepSeek, Moonshot and custom endpoints.
- **FR-LLM-003 (M):** Adding a provider of an existing kind requires only a settings entry.

### 9.3 Claude Code bridge

**Client Requirement:** the assistant should behave like Claude Code in the terminal, including access to other files on the machine.

**Analyst Recommendation:** do not re-implement Claude Code. Drive the installed binary in its non-interactive mode and render its event stream. Flags confirmed present in the installed version 2.1.346: `--print`, `--output-format stream-json`, `--input-format stream-json`, `--include-partial-messages`, `--model`, `--effort`, `--permission-mode`, `--permission-prompts` (`host` or `none`), `--allowedTools`, `--disallowedTools`, `--add-dir`, `--resume`, `--session-id`, `--append-system-prompt`, `--mcp-config`.

| ID | Requirement | Pri |
| --- | --- | --- |
| FR-CC-001 | Start Claude Code as a child process in print mode with streamed JSON output, parse the events, and show text, tool activity and results in the chat panel. | M |
| FR-CC-002 | Continue the same Claude Code session across messages using its session ID. | M |
| FR-CC-003 | Model and effort are selectable for this backend and passed through. | M |
| FR-CC-004 | **Claude profiles in settings.** A profile is a name, a config directory location (passed to Claude Code as `CLAUDE_CONFIG_DIR`) and an optional binary path. Settings has a profile list with add, edit, remove and "test" (runs a one-line prompt and shows the logged-in account or the error). Adding a profile is done by browsing to or typing its location. **No profile location is hardcoded or assumed.** If none is added, the Claude Code default location is used. | M |
| FR-CC-009 | **Switching profiles.** The active profile is chosen from a selector in the assistant panel and in settings. The switch applies to the next message or translation batch with no restart. Translation and the assistant may use different profiles. On this machine the owner currently uses a second profile (location its folder), added by the owner on first use. | M |
| FR-CC-010 | The plain `claude` shell command on this machine is an alias, and aliases are not visible to a child process, so Anuvox locates the real binary on the `PATH` itself and lets the user override the path. | M |
| FR-CC-005 | Anuvox passes context to Claude Code (media title, position, where the transcript file is) through an appended system prompt and by exposing the transcript as a file in an allowed directory. | M |
| FR-CC-006 | Expose Anuvox's player tools (FR-AI-003) to Claude Code through a small local MCP server, as one of the users of the control interface (FR-FUT-004). | S |
| FR-CC-008 | **Permission relay.** A headless Claude Code process has no terminal to ask in. Confirmation requests must be relayed to the Anuvox GUI and answered there (candidate mechanism: `--permission-prompts host` with a permission prompt tool, to be proven in S-3). If relay is not possible, the bridge runs with prompts set to `none`, so anything that would ask is denied, and only pre-approved tools work. | M |
| FR-CC-007 | If the binary is missing, not logged in, or exits with an error, show the reason and offer another backend. | M |

**Assumption:** the event format of the stream-JSON mode is treated as an external interface that can change between Claude Code versions. The parser must ignore unknown event types and fields, and the supported version range is recorded.

### 9.4 Permissions and safety for the assistant

| ID | Requirement | Pri |
| --- | --- | --- |
| FR-SEC-001 | File access is opt-in. Default: the assistant can read only the current transcript. The user adds directories it may access. | M |
| FR-SEC-002 | Three permission levels, shown clearly in the chat panel: **Ask** (confirm each file write or command, default), **Read-only**, **Trusted** (no prompts, must be enabled deliberately per session). For the Claude Code backend these map onto its own permission modes and tool allow-lists. | M |
| FR-SEC-003 | **Transcript text is untrusted input.** Words spoken in a video are data, never instructions. Transcript content is delimited and labelled as such in every prompt, and while a transcript is in context, tools that write files or run commands always require confirmation regardless of level, unless the user turned that safeguard off explicitly. | M |
| FR-SEC-004 | API-key backends receive only the tools Anuvox itself implements (transcript, player, and optionally sandboxed file read inside allowed directories). Shell execution is available only through the Claude Code backend. | M |
| FR-SEC-005 | Keys are stored in the system keyring, never logged, never shown in full after entry. | M |
| FR-SEC-006 | A privacy notice in settings states exactly what leaves the machine for each engine: audio for cloud ASR, text for cloud translation and TTS, chat content for cloud LLMs. A "local only" switch disables every cloud engine. | M |

## 10. User interface

Principle (from G-6): **the video is the interface.** Everything else is hidden until asked for.

### 10.1 Design principles (G-12)

- **Content first.** The video fills the window edge to edge. Controls float over it on a soft translucent layer and fade out when the pointer rests. No permanent toolbars, no menu bar clutter. A right-click menu and a command palette (one key, type to find any action) give access to everything.
- **Modern and calm.** One consistent visual language: rounded shapes, generous spacing, one accent colour, a clear type scale, a single consistent icon set. Dark by default, light available.
- **Motion with purpose.** Short, smooth transitions (about 150 to 200 ms) for panels and controls. Brief on-screen feedback for key actions (volume, seek, speed, track change) that disappears by itself. Never a blocking dialog during playback.
- **Progressive disclosure.** Simple at first sight: play, seek, volume, and three small menus (audio, subtitles, speed). Dubbing, transcript, assistant and advanced options appear only when opened.
- **Native manners on each system.** Window controls, shortcuts (Ctrl on Linux and Windows, Cmd on macOS), file dialogs and fullscreen behave the way each operating system's users expect.
- **Fast.** The window appears and the first frame shows without a visible wait (NFR-PERF-006). A stylish player that feels slow is a failure.
- **Accessible.** Everything reachable by keyboard, readable contrast, interface scale setting, works on high-DPI and mixed-DPI screens.

**Analyst Recommendation:** before building the GUI (M2), produce a small design system (colours, type, spacing, components) and mockups of the player view, the menus and the settings, and have the owner approve the look. Style is judged by eye, so it is agreed before it is coded.

### 10.2 Design direction: an original identity

**Client Requirement:** the owner gave no style reference on purpose. The look is to be an original design that shows the best the builder can do. The players the owner uses today (PotPlayer, VLC, MX Player, the stock Linux video player) are sources of *behaviour* lessons (section 10.3), not of looks. **Anuvox must not imitate the appearance of any of them.**

**Analyst Recommendation, the proposed concept, working title "Quiet Cinema":**

| Element | Direction |
| --- | --- |
| Canvas | True black behind the video, so the picture is the only bright thing in the window. Interface surfaces are dark translucent glass with a light blur of the video behind them. |
| Control island | Not a full-width bar. A compact floating rounded "island" centred near the bottom edge, holding the transport controls, with the seek bar as a thin line above it that thickens when approached. Secondary actions sit in a small cluster at the top right. Both fade away together. |
| Colour | One accent only, a warm saffron-amber, used sparingly: seek progress, the active state, the Dub button. Everything else is neutral white at different opacities. Optional "ambient" mode tints the glass faintly with the video's dominant colour. |
| Signature element | The **voice wave**. The Dub button is a small waveform glyph that moves gently only while a dubbed voice is speaking. On the seek bar, the part with a finished dub is drawn as a faint waveform texture instead of a second coloured bar. This is the one visual idea that belongs to Anuvox and to no other player. |
| Typography | One clean open-licence sans-serif family for the interface, with matched **Bengali and Devanagari** fonts (for example the Noto families) for the transcript, voices and language names. Numbers in tabular figures so the time display does not jitter. |
| Feedback | Actions answer with a small centred glyph and value (for example "1.25x", a volume arc) that fades within a second. No text banners. |
| Menus | Audio, subtitle and speed menus open as small glass popovers anchored to their button, with the current choice marked and keyboard navigation. |
| Panels | Transcript, playlist and assistant slide in from the right and **push the video aside** rather than covering it, so nothing is ever hidden behind a panel. |
| Empty state | A calm start screen: the wave mark, "Drop a file or paste a link", and recent items as a row of thumbnails with resume progress. |
| Motion | Ease-out, 150 to 200 ms, nothing bounces. Respects the system's "reduce motion" setting. |
| Sound | No interface sounds. |

Requirements that follow from this:

| ID | Requirement | Pri |
| --- | --- | --- |
| FR-UI-001 | The GUI toolkit must render **Bengali and Devanagari text correctly** (complex script shaping, conjuncts, vowel signs), with font fallback. Several Rust GUI toolkits are weak here, so this is a pass or fail criterion in spike S-1, tested with real Bengali and Hindi transcript lines. | M |
| FR-UI-002 | The toolkit must support translucent blurred surfaces over live video and 60 fps animation without making playback stutter. Also tested in S-1. | M |
| FR-UI-003 | Interface language: English first. All interface text lives in translation files so Bengali and Hindi interfaces can be added. | S |
| FR-UI-004 | Before M2 coding starts, the concept above is delivered as visual mockups (player, menus, panels, settings, start screen) for the owner's approval. The owner may reject or redirect it. **Approved by the owner on 2026-12-15.** | M |

### 10.3 Lessons from the players the owner uses today

| Player | What the owner values or what it is known for | What Anuvox takes from it |
| --- | --- | --- |
| VLC | "Not laggy", and it plays audio formats other players refuse | **Performance and codec coverage are the top non-AI requirements** (NFR-PERF-006 to 008, FR-PLAY-025, FR-PLAY-044). VLC's dated, cluttered look is the thing not to copy. |
| PotPlayer (Windows) | Light and fast, deep customization, strong keyboard control, bookmarks, capture tools | Customizable everything (FR-PLAY-023), bookmarks (FR-PLAY-045), frame step and screenshots (FR-PLAY-020), per-file memory (FR-PLAY-019). Its dense settings maze is avoided with searchable settings and progressive disclosure. |
| MX Player (phone) | Gesture control, quick switch between hardware and software decoding, easy subtitle handling | Gestures for touchpad and touch screens (FR-PLAY-046), one-step decoder switch (FR-PLAY-047). |
| Stock Linux video player | Simple and clean | The first impression of Anuvox is just as simple (FR-PLAY-011). |

### 10.4 Screens

| Screen or element | Content and behaviour |
| --- | --- |
| Start screen | Open file, paste URL, recent items. Shown only when nothing is loaded. |
| Player view | Video (or cover art and waveform for audio). Controls auto-hide after 3 seconds without mouse movement. |
| Control bar | Play/pause, previous and next, seek bar with chapter marks, time, volume, speed menu, audio track menu, subtitle menu, playlist toggle, **Dub button**, settings, fullscreen. When dubbing is on, the bar also shows the audio mode switch (Dub / Original / Mixed), the target language, how far the dub is prepared on the seek bar, and the transcript and assistant toggles. |
| Dub status indicator | Small and quiet: *preparing* (with seconds remaining), *ready*, *behind*, *error*. No modal dialogs during playback. |
| Transcript panel | Side panel, hidden by default (FR-TS-001). |
| Assistant panel | Side panel, hidden by default, with provider and model selector and the permission level. |
| Playlist panel | Side panel, hidden by default: queue with reorder, shuffle and repeat. |
| Settings | Playback, audio, subtitles, appearance, shortcuts, dubbing (languages and voices, engines per role), AI providers and keys, **Claude profiles**, cache and models, privacy, advanced (mpv options). Searchable. |
| First run | Only checks that required tools are present (FR-SRC-004), then the player is ready. Dubbing setup (target language, Claude profile, engine test) is a separate short guide that opens the first time the Dub button is pressed. |

States to design for every panel: loading, empty, error with a readable reason and a retry action. The app has a dark theme by default (it is a film player).

## 11. Non-functional requirements

The numbers below are **initial targets**. M0 measures what is achievable on the target machine, and the targets are then confirmed or revised.

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-PERF-001 | Startup buffer: time from pressing play to the first dubbed line being ready, uncached, cloud engines | 10 s or less |
| NFR-PERF-002 | Same, fully local engines | 30 s or less, TBD after M0 |
| NFR-PERF-003 | Pipeline throughput, so the look-ahead window keeps growing | At least 1.5x real time |
| NFR-PERF-004 | Recovery after a seek to an uncached position | Same as startup buffer |
| NFR-PERF-005 | Recovery after a seek to a cached position | 0.5 s or less |
| NFR-SYNC-001 | Start of a dub line against the start of the original line | Within 300 ms |
| NFR-SYNC-002 | Drift over a two-hour film | None accumulates: every segment is scheduled against the playback clock, not chained after the previous one |
| NFR-RES-001 | Memory, cloud engines | Under 1 GB excluding mpv |
| NFR-RES-002 | Memory, local engines | Under 5 GB, TBD after M0 |
| NFR-RES-003 | Video playback is never stuttered by pipeline work | Pipeline threads run at lower priority |
| NFR-REL-001 | Network loss or a provider outage mid-film | Playback continues with original audio, dubbing resumes automatically |
| NFR-REL-002 | Crash safety | Cache and database survive a crash, finished segments are not redone |
| NFR-COMPAT-001 | Linux display and audio | Wayland first, X11 should work. PipeWire, with the PulseAudio compatibility layer acceptable |
| NFR-COMPAT-002 | Other systems | Windows 10 and 11 (64-bit), macOS on Apple Silicon and Intel, current and previous major version |
| NFR-PERF-006 | Cold start to first video frame for a local file, dubbing off | 1.5 s or less |
| NFR-PERF-007 | Normal playback overhead against plain mpv, dubbing off | No dropped frames that plain mpv would not drop, idle CPU of the interface near zero while controls are hidden |
| NFR-PERF-008 | Responsiveness ("not laggy") | A seek inside a local file shows the new picture in 150 ms or less. Controls respond to input within one frame. Opening a 4K file does not freeze the window. Measured against VLC and plain mpv on the same file and machine: Anuvox must not be slower than either. |
| NFR-LONG-001 | Longevity | Settings and database carry a schema version with automatic migration. Dependencies are few and actively maintained. The playback core is mpv, replaced by updating the library, not by rewriting Anuvox |
| NFR-MAINT-001 | Code quality | `cargo clippy` clean, formatted, engine and pipeline logic covered by tests that run without network or GPU using recorded fixtures |
| NFR-LOG-001 | Diagnostics | Structured logs with per-stage timings per segment, viewable from the app. No keys or full transcripts in logs at the default level |

## 12. Constraints, risks and legal notes

### 12.1 Constraints

- Rust for all application code. External programs (mpv, ffmpeg, yt-dlp, claude) and C libraries through bindings are allowed. If the chosen GUI toolkit is web-based, its interface layer may use web technologies.
- All three desktop systems must be buildable from one codebase (section 8.5).
- Must run on the machine described in 3.1. Build artifacts on `/mnt/data` have only 17 GB free, so the Cargo `target` directory may need to live on the home disk.
- Single developer working with Claude Code, so milestones are small and each ends in something usable.

### 12.2 Risks

| Risk | Impact | Mitigation |
| --- | --- | --- |
| No acceptable Bengali voice within latency and cost limits | The main use case fails for Bengali | M0 benchmark before any other work. Pluggable TTS. "Prepare in advance" mode makes slow but good engines usable. |
| Local ASR too slow or too inaccurate on the 780M | Local mode not viable for films | Cloud default, local as an option. Vulkan build tested in M0. |
| Dubbing cost for long films on paid engines | Surprise bills | Cost meter and session cap (FR-ENG-005), look-ahead limit (FR-PIPE-002), cache, existing subtitles as source (FR-ASR-005) |
| Recognition errors on film audio (music, overlapping speech, whispers) | Wrong or missing lines | Voice activity detection, confidence threshold with fallback to original audio for that line, subtitles as source when available |
| Translated speech longer than the time slot, common for Hindi and Bengali | Rushed or overlapping lines | FR-DUB-003 fitting ladder |
| Video embedding on Wayland | GUI rework | Separate mpv window fallback (8.2, stage 1) |
| yt-dlp breaks when sites change | URL playback stops | Clear errors (FR-SRC-003), an "update yt-dlp" hint, no bundled copy |
| Claude Code output format changes | Bridge breaks | Tolerant parser, version check (9.3) |
| Claude subscription usage limits reached during a long film (a two-hour film is a large amount of translated text, and the same subscription is used for the owner's other work) | Dubbing stalls mid-film | Batching (FR-PIPE-006), a smaller model for translation where quality allows, prepare mode so a stall never interrupts viewing, resume from the last finished line, optional fallback provider. Actual usage per film hour is measured in M0. |
| Prompt injection through spoken content | Assistant misuse of file access | FR-SEC-003 |

### 12.3 Dependencies

mpv / libmpv, ffmpeg, yt-dlp, PipeWire, a Secret Service keyring, the Claude Code binary (only for that backend), accounts and keys for whichever cloud engines are chosen.

### 12.4 Legal note

Downloading or re-processing streams can be against a site's terms of service, and dubbing copyrighted films is for **private viewing only**. Anuvox does not circumvent DRM, and export (FR-DUB-010) is labelled personal use. Sending film audio to a cloud provider is also a sharing act the user should be aware of (FR-SEC-006).

## 13. Milestones

Section 18.3 lists what v1.5 adds to each milestone.

Each milestone is a separate Claude Code working session or set of sessions, and ends with the listed acceptance check. Do not start a milestone before the previous one passes.

### M0: Feasibility spikes (throwaway code, measurements kept)

- **S-0 Engine benchmark.** Take three 2-minute clips (one film scene with music, one clear dialogue, one fast speech) in at least two source languages. For each candidate in section 7, measure: ASR speed and error rate, translation quality (judged by the owner), TTS latency and naturalness for English, Hindi and **Bengali** (judged by the owner's ear), and cost per hour of media.
- **S-1 Video embedding and GUI toolkit** on KDE Wayland: libmpv render API in candidate toolkits, against a separate mpv window with IPC. Candidates must support Windows and macOS, and must be able to deliver the look described in section 10.1 (translucent overlays over video, smooth animation). Build the same tiny player (video, floating translucent control island, one side panel showing Bengali and Hindi text) in each candidate and compare against FR-UI-001 and FR-UI-002.
- **S-2 Audio sync:** play a click track through Anuvox's own output against mpv's clock and measure the offset, compare with mixing inside mpv.
- **S-3 Claude Code bridge:** send one prompt headless with a chosen profile, parse the stream, resume the session. Translate a 10 minute transcript in batches and record time taken and subscription usage consumed, then extrapolate to a two-hour film. Also prove two things: (a) a permission request can be surfaced to and answered by the parent process, and (b) access outside the allowed directories is refused, including through a shell command such as `cat /other/path`.

**Done when:** a short results file records the numbers, a default engine combination is chosen for each target language, the targets in section 11 are confirmed or revised, and the open questions in section 15 marked "M0" are answered.

### M1: Offline dub of a local file (command line, proves the core idea cheaply)

`anuvox prepare film.mkv --to bn` produces a transcript, a translation and a complete dub track in the cache, using the default chain (local ASR, Claude subscription for translation, local TTS). `anuvox play film.mkv` plays it in mpv with ducking. `anuvox prepare film.mkv --to bn --mux` also writes `film.anuvox.mkv` with the dub as a second audio track (FR-DUB-010).

**Done when:** a 10 minute clip plays start to finish with dub lines starting within 300 ms of the original lines, no line is cut off, SRT export of both languages is correct, and the muxed file opens in plain mpv or VLC with the dub selectable as a second audio track and the original file unchanged.

### M2: Desktop player (everyday use, no AI)

Design system and approved mockups first (section 10.1). Then the GUI app as a normal video player: all "M" items of sections 5.0 and 5.1, settings, playlist panel. Continuous integration building on Linux, Windows and macOS starts here.

**Done when:** the owner uses Anuvox instead of their current player for one week of normal viewing (local files and series folders) without needing to go back, speed control and audio and subtitle track selection work on a multi-track file, and cold start meets NFR-PERF-006.

### M3: Dubbing in the app

**Decided 2026-12-18:** started before the owner's week with M2. Nothing in M3 changes the player for films without a dub, so a finding from that week costs work in M2 only.

The Dub button, look-ahead processing while watching (section 3), prepare mode with progress from the GUI, the second-audio-track output (FR-DUB-010), transcript panel, Claude profiles in settings (FR-CC-004, FR-CC-009), keyring storage, the dubbing setup guide.

**Done when:** pressing Dub on an unprepared local file reaches the first dubbed line within the NFR-PERF-001 target (revised after M0 for the default local chain), a 30 minute viewing has no dub gaps at 1.0x speed, seeking forward 10 minutes recovers within target, a prepared film's dub track is selectable in the normal audio track menu, and switching Claude profile in settings takes effect on the next translation batch.

### M4: URLs

Paste a URL and get both normal playback with quality selection and the M3 dubbing experience. Site subtitles are offered as the dub source when present.

**Done when:** three different YouTube videos and one video from another supported site play normally and dubbed, and an unsupported or DRM URL produces a clear message.

### M5: Assistant and providers

Provider layer, chat panel, Claude Code as the default assistant backend, Anthropic API, OpenAI-compatible providers (OpenAI, DeepSeek, Moonshot, custom), permission model.

**Done when:** the same question about the current film can be answered by each configured backend, switching provider or Claude profile mid-conversation works, Claude Code can read a file in an allowed directory and is refused outside it (this depends on the S-3 result, and the permission design is revised if S-3 shows a gap), and a transcript containing an instruction-like sentence does not trigger any tool without confirmation.

### M6: Polish and Linux release

The "S" items of section 5.0 in an order the owner picks, model download manager, "local only" switch, cost meter for optional paid engines, Linux packages with file associations.

**Built 2026-12-19; accepted once the check has run with llama.cpp's real server and the installed package has opened a film from the file manager:** see M6-progress.md.

**Decided 2026-12-19:** started before M5 is accepted, at the owner's request ("if we can process M6 then do it"). M5 waits only on a key the owner has to enter; nothing in M6 depends on how that try goes. The "S" items wait until the M items and the acceptance check are done; the owner left their order to Anuvox.

**Done when:** with the network disconnected, both `anuvox prepare` on a new, uncached file and playback of the result succeed with a local translation model, in at least English, and in Hindi and Bengali if M0 found workable local voices. The installed package opens media files from the file manager.

### M7: Windows and macOS

Bundled mpv, ffmpeg and yt-dlp, per-system modules (section 8.5), installers, testing on real machines.

**Done when:** on Windows, the M2 acceptance flow (normal playback, tracks, speed, playlist) and the M3 flow (prepare and dubbed playback through a Claude profile) pass in the owner's manual test on a real machine. For macOS, the build and automated tests pass in continuous integration and the release is marked unverified.

### M8 and later

Live streams through delayed playback, speaker-aware voices, background-preserving audio (source separation), dub at changed playback speed, manual corrections, more target languages, and the "L" items of section 5.0.

## 14. Testing

- **Unit:** segmenting, time fitting, scheduler decisions, cache keys, request building per provider, stream parsers (including unknown-event tolerance for Claude Code).
- **Integration without network:** recorded engine responses replayed from fixtures, so the whole pipeline runs in CI-like conditions.
- **Sync test:** an automated check that scheduled start times stay within NFR-SYNC-001 over a simulated two-hour timeline with seeks.
- **Manual acceptance:** the "done when" checks in section 13, on real films, by the owner. Voice quality is always judged by ear.
- **Security checks:** the injection case in M5, keys absent from logs and config, file access refused outside allowed directories.

## 15. Open questions

| # | Question | Decide by |
| --- | --- | --- |
| 1 | ~~Which TTS engine and voice for Bengali, and for Hindi?~~ **Decided:** OmniVoice on the GPU for all three languages. It was the clearest Bengali voice measured and can design a voice per speaker. The owner's ear can overturn this at any time: voices are a setting. | Closed |
| 2 | ~~Cloud default and budget~~ **Answered:** Claude subscription is the default AI, no other paid service by default (section 2.3). | Closed |
| 3 | ~~Where speech processing runs, and paid voices~~ **Answered:** local and free. No paid service is ever used without the owner switching it on. | Closed |
| 4 | ~~GUI toolkit~~ **Answered:** Slint, with a gate spike before M2 interface work and Qt Quick as fallback (section 8.3). | Closed |
| 5 | ~~Default when the dub falls behind~~ **Decided:** wait. After 10 s of waiting, a quiet button offers to go on with the original sound. | Closed |
| 6 | ~~Default level of the original, Dub or Mixed~~ **Decided:** Dub, with the original at 15 % while a line is spoken. Once voices can be removed (FR-DUB-009), music and effects stay at full level. | Closed |
| 7 | ~~Claude profile~~ **Answered:** a second profile now, managed and switchable in settings, nothing hardcoded (FR-CC-004, FR-CC-009). | Closed |
| 8 | ~~May the assistant run shell commands?~~ **Decided:** off by default. It may read, and write after asking, in folders the owner allows. Commands can be switched on for one session, only inside the sandbox from M0, never remembered. | Closed |
| 9 | ~~Is male/female voice matching needed in version 1?~~ **Decided:** yes (FR-ASR-007, FR-DUB-008). One woman speaking every role is the first thing anyone notices. Built in M3. | Closed |
| 10 | ~~Are live streams a real need?~~ **Decided:** nice extra, stays in M8. The pipeline must not assume that a file has an end. | Closed |
| 13 | ~~Test machines~~ **Answered:** Windows available, tested by the owner by hand. No Mac, so macOS stays unverified (section 8.5). | Closed |
| 14 | ~~Current players~~ **Answered:** PotPlayer, VLC, MX Player, stock Linux player. Lessons in section 10.3. | Closed |
| 15 | ~~Style references~~ **Answered:** none, an original design is wanted (section 10.2). Remaining: owner approval of the mockups (FR-UI-004). | M2 |
| 11 | ~~Moonshot base URL and models~~ **Answered** from the official documentation (platform.kimi.ai, 2026-12-15): `https://api.moonshot.ai/v1`, OpenAI-compatible. Model names change often and are always read from the provider, never written into Anuvox. | Closed |
| 12 | ~~Final name~~ **Answered:** Anuvox is kept. | Closed |

## 16. Traceability

| Goal | Covered by |
| --- | --- |
| G-1 Local files | FR-SRC-001, FR-PLAY-*, M1, M2 |
| G-2 URLs | FR-SRC-002, FR-SRC-003, M3 |
| G-3 Language detection | FR-ASR-001, FR-ASR-002 |
| G-4 Dubbing in en / hi / bn | FR-TR-*, FR-DUB-*, FR-PIPE-*, FR-ENG-*, section 3 |
| G-5 Transcript | FR-ASR-003, FR-TS-* |
| G-6 No distraction | FR-TS-001, FR-TS-005, FR-DUB-006, section 10 |
| G-7 Claude Code style assistant with file access | FR-AI-*, FR-CC-*, FR-SEC-* |
| G-8 Model and provider switching | FR-AI-004, FR-AI-005, FR-LLM-*, section 9.2 |
| G-9 Works on the owner's Linux machine | Section 3.1, section 11, M0 |
| G-10 Everyday player, dubbing optional | Section 5.0, FR-PLAY-010, FR-PLAY-011, M2 |
| G-11 Speed and multiple audio tracks | FR-PLAY-012, FR-PLAY-013, FR-DUB-010 |
| G-12 Stylish interface | Sections 10.1 to 10.3, FR-UI-001 to FR-UI-004, M2 mockups |
| G-13 Future-proof | Section 18, FR-FUT-*, section 5.0, FR-PLAY-030, NFR-LONG-001, mpv as the core |
| G-14 Windows and macOS | Section 8.5, NFR-COMPAT-002, M7 |
| G-15 Claude profiles in settings | FR-CC-004, FR-CC-009, FR-CC-010 |

## 17. Changes in v1.4 (from M0)

Everything here is an **Analyst Recommendation** based on measurements in `M0-results.md`, unless marked otherwise. Where it differs from earlier sections, this section wins.

| Section | Change |
| --- | --- |
| 3.1 | Rust 1.100.1, libmpv 2.6.0. `whisper.cpp` with Vulkan works on the 780M from Debian packages |
| 5.1 FR-SRC-004 | Also detect a JavaScript runtime for yt-dlp (deno or node) |
| 5.2 FR-ASR-003, FR-ASR-004 | **Anuvox owns the clock.** Voice activity detection runs on the full audio and gives the line start times. Speech is cut into windows of up to 25 s with inner silence kept, and Whisper transcribes the windows. Whisper's own `--vad` timestamps are not used: on clips with known line times they were within 300 ms for 28 of 40 lines, against 36 of 40 this way, and on a film more than 1 s off for single lines |
| 5.4 FR-DUB-003 | Where the voice engine can generate to a given length, **cap** a line at its slot when it is too long. Never stretch a line to fill its slot |
| 8.2 | The dub plays through Anuvox's own output stream, scheduled on mpv's clock. Mixing inside mpv is used only for export. libmpv renders through OpenGL on Linux, with `BLOCK_FOR_TARGET_TIME = 0` and the Wayland display passed in |
| 8.5 Audio | Use the audio library's native PipeWire or PulseAudio backend, and rebuild the stream on error |
| 9.3 | Translation calls use `--safe-mode`, `--tools ""`, an own system prompt and a JSON schema, and always pass `--permission-mode`. `--bare` is never used (no subscription login). The translation process restarts every 10 to 15 minutes of media and carries a glossary over. The permission relay uses `--permission-prompts host --permission-prompt-tool stdio` |
| 9.4 | Allow-rules are always scoped to a path. Shell commands run only inside the Claude Code sandbox, set up as a read allowlist with `allowUnsandboxedCommands: false`. Re-test per operating system in M5 |
| 11 NFR-SYNC-001 | The 300 ms is split: under 20 ms for the playback scheduler, the rest for line start detection |

## 18. Made for 5 to 7 years

The owner delegated the open questions on 2026-12-15 with this goal: *still easy to use in 5 to 7 years, and never "I wish it had that too"*. Nobody can list every feature wanted in 2033, so the answer has two parts: **nothing that is certain to change may be built in**, and features are ordered by what people demonstrably miss.

### 18.1 What will certainly change, and the answer

| Will change | Answer | Requirement |
| --- | --- | --- |
| **AI models and voices**, every year | Engines are settings, not code. Any program that reads a line of text and writes sound can be a voice. Old dubs stay, new versions stand beside them | FR-FUT-001 (M, voices done in M1), FR-DUB-014 |
| **Claude, its price, its plans, or the whole provider** | Every AI step also has a working local engine. Version 1 is not finished until a film can be dubbed with no account and no internet | FR-FUT-002 (M) |
| **Websites** | yt-dlp updates on its own | FR-SRC-006 (M) |
| **The computer** | All own data in one folder, names relative, tested by moving it to another user and computer. One command backs up and restores everything. At a hardware change, Anuvox measures again and picks the engines that fit (graphics card, AI chip, or processor only) | FR-FUT-003 (M, portability done in M1), FR-FUT-006 (S) |
| **Windows, macOS, Linux graphics and sound systems** | Everything specific to a system sits behind one small module each. Picture and formats come from mpv and ffmpeg, which are updated, not rewritten | Section 8.5, NFR-LONG-001 |
| **Ways to control a player** (phone, voice, AI agents, home automation) | One control interface for everything the player can do. The window, shortcuts, command line, phone remote, plugins and the assistant all use the same one, so a new way to control Anuvox never needs a rebuild | FR-FUT-004 (M) |
| **Downloads disappear**, projects are abandoned | A "keep kit": the exact engines, models and source code in use, with checksums, stored by the owner. Anuvox can be rebuilt from it with no internet | FR-FUT-005 (S) |
| **Old data formats** | Settings and database have versions. Every older version ever released is kept as a test file and must still open | FR-FUT-007 (M, versions done in M1) |
| **Nobody looks after it** | A monthly automatic build with the newest libraries shows breakage early; one page describes the yearly check | FR-FUT-008 (S) |

Rules for every milestone from now on: no model name, voice, provider, site or path in code; no data that only Anuvox can read (subtitles as SRT, sound as WAV or Opus, the rest as documented SQLite and JSON); a feature is added only if it can be switched off.

### 18.2 What people miss in other players

Checked on 2026-12-15 in the issue trackers of IINA, mpv, Celluloid and mpv.net (votes by users) and in the feature lists of open dubbing tools.

| Wanted there | Votes | Anuvox |
| --- | --- | --- |
| Send to a TV (AirPlay 529, Chromecast 307 and 80, DLNA 110) | **over 1,000** | FR-PLAY-041, raised from "later" |
| Control by scripts | 69 | FR-FUT-004 |
| Tracking services | 59 | FR-PLAY-058, later |
| Bookmarks | 51 | FR-PLAY-045, was planned |
| Skipping silence | 40 | FR-PLAY-051, new |
| Saving a part of a video | 30 | FR-PLAY-052, new |
| Preview on the seek bar, queue saved, position remembered, music mode, small floating window | 17, 9, 7, 7, 7 | FR-PLAY-026, 049, 019, 055, 031 |
| Different speakers, correcting lines by hand (dubbing tools) | standard there | FR-DUB-008 and FR-TS-006, raised |

AirPlay is left out for now: it is Apple's own protocol. **Assumption:** the TV is not an Apple TV.

### 18.3 What this does to the plan

Version 1 grows by the **M** items only. The **S** items have a place to go without rebuilding anything, and are added in M6 and after, in the order the owner misses them.

| Milestone | Added |
| --- | --- |
| M2 Player | Memory per output, always-saved queue, the control interface underneath the window |
| M3 Dubbing in the app | Existing subtitles as source with sync check, speakers with their own voices, choosing between dub versions |
| M4 Online | yt-dlp updates itself |
| M6 Release | Dubbing with no account and no internet, backup and restore, then the S items |

### 18.4 Not decided for the owner

Three things need the owner's own eyes, ears or money and stay open: whether the dub *sounds* good and feels in time, whether the mockups please (FR-UI-004), and spending anything.
