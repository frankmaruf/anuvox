Stand-ins for the programs that make a dub, for tests of the studio and the window. They need no models, no graphics chip and no account, and cost nothing. `settings.sh FOLDER` prints settings that use them.

- `vad`: finds two seconds of speech in every five, whatever the sound is.
- `whisper`: recognizes one Japanese sentence per window.
- `claude`: "translates" into ready-made Bengali sentences. The file `behave` in its profile folder changes it: `limit` is a used-up plan, `broken` dies, a number waits so many seconds before each answer, and two numbers (`13 2`) make the first answer slower than the others. It notes every question in `log` there, and every start in `started`.
- `llama-server`: the model on this computer, as llama.cpp's server: `/health` and OpenAI's chat API, "translating" every line into "অনুবাদ ID". A model file named with `crash` ends at once; `STANDIN_LOCAL_LOG` gets a line per batch.
- `voice`: says one second of a tone per line. `STANDIN_VOICE` is the waiting time per line.
- `yt-dlp`: answers for addresses without asking any site. `...?f=FILE&d=SECONDS&lang=LANG&subs=LANG` is a film whose sound and picture are FILE; addresses with `unsupported`, `unavailable` or `drm` fail as yt-dlp 2026.12.06 did. Picture and sound come as separate formats, as from YouTube; `&refuse=ID` makes the site refuse the sound format ID (an address that cannot be opened, a fetch that fails with "HTTP Error 403") until a choice leaves it out.
