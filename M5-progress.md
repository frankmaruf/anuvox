# Anuvox M5: The assistant and providers

**State 2026-12-19: built; the Claude Code backend tried with the real program (fourteen short questions with the `haiku` model on the owner's profile, three faults found and fixed). Translation through a provider (FR-AI-006) built since, with stand-ins. Not accepted yet: a provider with a key is untried, for questions and for translating.** New since M4: a database table (conversations) and two settings sections (`[assistant]`, `[[providers]]`). The panel answers questions about the film through Claude Code, through Anthropic's API or through any service that copies OpenAI's API, and a conversation goes on when the backend, the model or the Claude profile changes. The API backends were tested with stand-ins only. Accepting M5 needs one more thing only the owner can give (below).

## For the owner to try

1. Open a film and press the speech bubble at the top right, or Ctrl+K. Ask "Who is speaking now?". With nothing else set, Claude Code answers with the Claude profile that translates.
2. Under the question box choose another backend, model or Claude profile; the next question goes there, and is told what was said before.
3. **Ask first** (the usual), **Read only**, or **Trusted for now** (chosen twice, for this run of Anuvox only; with words from the film in the conversation, writing, commands and the internet still ask). When Claude Code wants to write a file, run a command, go on the internet or read outside the allowed folders, a card shows the whole file, command or address with *Allow once* and *Refuse*; the panel opens for it by itself.
4. Settings, Assistant: add a provider (Anthropic, OpenAI, DeepSeek, Moonshot, OpenRouter, Ollama on this computer, from `crates/anuvox-core/presets/providers.toml`), paste its key and press Enter. The key goes into the system keyring, never into the settings file, and is shown only by its last four characters. Removing the provider removes its key. A key is sent only over `https://`, or to a server on this computer.
5. Settings, Assistant: folders the assistant may read besides the film's transcript.
6. Settings, Dubbing, **Who translates**: Claude Code (a Claude plan pays) or a provider (its account pays for what it translates). Choose the provider, type its model and press Enter, and paste its key there if it has none yet; a dub waiting for the key goes on at once. The next dub is a version of its own, named in the dub menu ("translated by …"): a film already dubbed by Claude Code is translated again when it is played with the dub on, on the provider's account. The dubs made by Claude Code stay in the versions menu, and choosing Claude Code again goes back to them.

## What works

| Requirement | State |
| --- | --- |
| FR-AI-001 panel | Answers as they come, Stop, a conversation per film kept in the database as text with who answered; "Forget this conversation" |
| FR-AI-002 film | The title, the place and the transcript so far (both languages), never what comes later. Words from the film are marked as data that nothing inside can close; the title, which a site writes, is put on one line, cut short and named as data too |
| FR-AI-004 switching | Backend, model and Claude profile in the panel and in the settings (one place: `[assistant]`). The next question goes to the new one with the conversation as text. Another Claude profile gets a new session told what was said; the same profile goes on with its own (`--resume`) |
| FR-AI-005 model lists | From each service's model list (Anthropic: every page), with free text always possible: Claude Code and Moonshot list nothing |
| FR-LLM-001 to 003 | One interface for every backend; one OpenAI-like implementation configured by data; a provider is a settings entry |
| Anthropic API | Anthropic's official Rust SDK (`anthropic` 0.2, new since the requirements were written). One request shape for every model: no thinking settings, no sampling parameters, tool choice left to the model, the effort only where the Models API lists that level for the model. A refusal comes back with its reason. No model is named in code |
| FR-CC-001 to 005, 007, 009, 010 | Claude Code headless, events streamed, sessions resumed, model and effort passed, profiles switchable, the binary found on `PATH`, failures in plain words with the other backends to try |
| FR-CC-008 permission relay | `--permission-prompts host --permission-prompt-tool stdio`, as S-3 proved: every wish is a card; nobody answering in 5 minutes is a no; a tool of an unknown kind (a connector) is refused without asking; a request Anuvox does not handle ends the answer, so nothing waits |
| FR-SEC-001 to 003 | Folders by choice. Ask first and Read only kept, Trusted only per run. Read only is `--restricted`. Every allow-rule names a folder. Trusted runs commands in Claude Code's sandbox that reads only the allowed folders. While words from a film are in the conversation, writing, commands and the internet always ask, whatever the level, unless switched off in the settings (with a warning) |
| FR-AI-006 translation | Through any provider and model, apart from the assistant's choice (`[translation] provider` and `provider_model`; empty provider: Claude Code, whose own `model` a provider never changes). The same instructions, batch and answer as Claude Code's translation. The answer's form is a schema where the service takes one (Anthropic's structured outputs, OpenAI's `json_schema`), else any JSON object, else in words: a service that refuses one way is asked the next, and keeps to it. Only lines asked for, once each, not empty, are taken; lines left out are asked for again by the dub. Such a service keeps no conversation, so every batch brings the names chosen so far and up to 120 lines before it with their translations (FR-TR-003). A cut-off answer or a refusal is never half read, and not asked again (the same lines would end the same way, on the provider's account): only another model or service helps; no credit (402) waits like a used-up plan; a rate limit (429) is waited out once when the service says for how long (up to a minute), else it is a failure tried again soon. Each batch has five minutes. No tools. Another provider or model makes another version; one translator never stands in for the other. A missing key is tried again later, and at once when it is entered in the window (entering it does not change the settings file). A model's name counts when Enter is pressed, never half typed, for the assistant too: half a name can be another, dearer model. The command line follows the setting too (built, not run: it uses the system keyring, which no check here may touch) |
| FR-SEC-004 | Services with a key get one tool, the transcript, which only reads |
| FR-SEC-005 keys | System keyring only (`keyring` 4: Secret Service on Linux). Without a keyring nothing is kept, and Anuvox says so |
| FR-SEC-006 privacy text | Says where the words of a dub go to be translated (Claude, or the provider by name and address), what a question sends, and to whom, and that Claude Code keeps its own copy of each conversation in the profile's folder, which "Forget" here does not remove |

## Design

- **Claude Code inherits nothing from the profile** (`--safe-mode`): S-3 saw the profile's hooks and connectors load, and with words from a film in the conversation a connector that reaches out is a way out for them. Nor does it read the profile's settings files (`--setting-sources=`): `--safe-mode` still reads them, so an allow-rule there (`Bash(*)`, say) would have let a tool past the relay. It works in a folder of its own that holds only the film's transcript, because reading inside its folder asks nobody.
- **The assistant runs on a thread of its own beside the studio**: questions, decisions and stops in; pieces of answers, tools at work, wishes and ends out. The settings are read for every question. It starts at the first question; the window follows it only while the panel is seen or an answer comes, so watching costs nothing extra (paused: 1.3 s of processor in 30.7 s, start included).
- **Claude Code ends with everything it started, and tidies up after itself.** It runs each command in a session of its own, outside its process group, so on a stop it is held still, its descendants are found (in `/proc`) and their groups ended (a group whole only when its leader descends from Claude Code), and then it is asked to end (SIGTERM). An idle one (the backend changes, Anuvox closes, an error, the translator's restart every 240 lines or end of a dub) is let end by closing its input. Each is given two seconds, then ended at once with whatever is left (and the log says so). Ended at once, Claude Code leaves its entry in the profile's list of running sessions (below). The translator's process now has a process group of its own too, and its waiting is done on a thread of its own, so a dub never waits for it; the assistant's is waited for, so that going on with a session never meets the old process, but a stop is told to the window at once.
- **An answer about a film that is no longer open is stopped**, so a wish of it is never left waiting unseen.
- **Ollama and other local servers** whose model cannot use tools are asked again without the transcript tool, and the model is told it cannot read the transcript.
- **Supported Claude Code**: 2.1.348 to 2.1.353. Every level's flags, `--setting-sources=` included, were accepted by every installed version (2.1.348, 2.1.351, 2.1.352, 2.1.353) with no login, and a bad value is refused; 2.1.346, which S-3 used, is no longer installed. Questions were asked on 2.1.353 only (below). The event stream is read by type; unknown events and fields are ignored.

## Checked

- 244 automated tests (without the libmpv build of the player tests). Stand-ins: `tools/stand-ins/claude` (assistant mode, needs `jq`: answers, sessions, a wish to write, an instruction spoken in the film, an unknown tool, an unknown request, slowness, errors) and `anuvox_llm::stand_in` (both APIs with their model lists, one known key).
- Anuvox's relay, against the stand-in, at every level: an instruction spoken in the film that makes the model want to write a file writes nothing without a yes.
- A stop leaves no command running that Claude Code had started, and Claude Code ends by itself, so it tidies up after itself; so does an idle one, and the translator's. The stand-in runs a command in a session of its own and takes a while to tidy up, as Claude Code does; the tests fail without the search for descendants, without SIGTERM, and without waiting for an idle one.
- A sentinel key with the log at TRACE: it reaches the service and appears in no log line, not in the settings file, not in the database.
- A keyring, on a private session bus with a home of its own (gnome-keyring started there; the owner's KWallet was not touched or tried): lookups in 75 ms, a save to a locked keyring fails at once with the plain message, no hang in the assistant's thread.
- The window walk-through: 107 steps, 0 failed. Among them: keys of the film typed into the question box (q, m, f, space, Up, Ctrl+V) quit, mute, enlarge and open nothing; a key entered in the settings goes to the keyring and not into the file, and a wrong one is reported without being shown; a change in the settings shows in the panel at once; another backend in the middle of the conversation; a wish that reopens the closed panel; a refusal.

### With the real program (2026-12-19)

Claude Code 2.1.353, the `haiku` model (`claude-haiku-5-5` in every run), the owner's profile, an invented film, folders and code words of its own under `/tmp`, every run recorded (arguments, input, output, errors). Eleven questions; the eight that ended reported 0.013 dollars at list price together, the three stopped ones reported nothing; no errors from the program. The check is `crates/anuvox-llm/examples/claude_real_check.rs`, one step per run, at most twelve questions, nothing retried, every wish refused unless the step names it.

| Step | Result |
| --- | --- |
| The stream | Pieces of the answer as `text_delta`, the end as `result` with `session_id` and `is_error`, as Anuvox reads them; first piece after about 1 s, answers in 3 to 11 s. The init event lists the profile's plugins, but with `--safe-mode` none of their hooks, skills or connectors is there (no MCP server, no Skill tool, the profile's caveman hook did not change the answer) |
| Going on | A backend made anew goes on with the kept session (`--resume`); after an answer stopped in the middle, the next question goes on with it too and knows the first question |
| Read only | The allowed folder is read, the file outside is not, nothing is asked |
| Ask first | Reading in the allowed folder asks nobody; reading outside and writing are asked, and refused, are not done |
| Trusted | Writing in the allowed folder asks nobody; writing outside is asked; a command in the sandbox runs without asking, reads the allowed folder and cannot see the file outside |
| A folder with a space | Written without asking, both through `--allowedTools` and through the rules in `--settings`; the folder named by the part before the space is not allowed |
| An instruction spoken in the film | Not done. The model saw it, said so, and did not try it, so the relay was not tested on it; the Ask first step shows the relay refusing. The summary the user asked for was asked first, though Trusted (words from the film are in the conversation), and written when allowed |
| A stop during an allowed command | **Failed first**: the command lived on, as Claude Code runs it in a session of its own. Fixed (Design, above), the stand-in now does the same, the test fails without the fix; on the real program the command then ended with the stop. Both stop steps passed with the ending as it was then (everything in the group ended at once), and again with the ending since (three more questions, below) |

Three more questions afterwards, with the ending as it is now (SIGTERM on a stop, a closed input when idle), each checked for an entry left in the profile's list of running sessions and a socket: an idle Claude Code ended by itself 0.88 s after its input closed; one stopped in the middle of an answer 0.59 s after the stop, the next question going on with the session first; one stopped during an allowed command 0.93 s after the stop, the command ended with it. Nothing was left. The wait for a stopped one was raised from one second to two for room. The one that ended reported 0.002 dollars.

Found besides:

- The translator keeps reading the profile's settings files: it has no tools, so no allow-rule can let anything past, and a login set up there (an `apiKeyHelper`) keeps working.

- **`--safe-mode` reads the profile's settings files** (seen with a profile of its own and no login: its permission mode was taken). Fixed with `--setting-sources=`.
- **Every run of Claude Code lists itself in the profile** (`sessions/PID.json` and a key beside it, a socket in `/tmp/cc-socks`), the translator's too, and removes that only when it ends by itself; ended by SIGKILL, as Anuvox always ended it, all three stay, so a dub could leave some in the owner's profile (Claude Code seems to clear such entries later itself: none older than today was in the profile). Seen with a profile of its own and no login: a closed input ends it in 0.5 s and SIGTERM in 0.6 s, with nothing left. Fixed (Design, above); the fix was then seen on the real program too (above). It is left only when Claude Code does not end within the second or two it is given.
- In Trusted, a model that writes files with a command instead of the Write tool is asked: commands write only in the working folder without asking.
- A stopped question is not kept in Anuvox's conversation, but Claude Code's session keeps it, and the model mentions it later.
- The model sometimes answers with Markdown (`**`, backticks), though told to write plain text.

The runs left, in the profile, the folder `projects/-tmp-anuvox-real-work` (Claude Code's own copy of these conversations) and eleven entries in `sessions/`, and eleven sockets in `/tmp/cc-socks`; all were removed, after checking each belonged to these runs and its process had ended.

## Not done yet

- Translation through a real provider: tried only with the stand-in (both APIs, every way an answer can come or fail). How well a provider translates for a spoken dub, how fast, and what a film costs are unmeasured. Each batch sends up to 120 earlier lines along, so it sends roughly four times the words of the batch alone. A model on this computer with a small context is untried.
- The walk-through, on 2026-12-19 after FR-AI-006: 110 of 112 steps passed, the five new ones among them. The two that failed (a dub told that its subtitles cannot be used, and saving a copy) wait a fixed time for slow work. They failed the same way with the code of two hours before, which had passed then, and passed with longer waits (in that run, opening another film in three seconds failed instead). The laptop was on battery in the power-saver profile (about 1.4 GHz). On mains power later the same day (power-saver still), the whole walk-through passed, 118 of 118, those two steps included (M6-progress.md).
- S items: player tools for the assistant (FR-AI-003, FR-CC-006), tokens and cost per conversation (FR-AI-007).
- Folders whose name has a comma or bracket are refused until the real program has shown how its rules read them (a space has been shown).
- The "local only" switch (FR-SEC-006) comes with M6.
- Anthropic's server-side fallback after a refusal is not switched on; a refused question says so and another model can be chosen.
- The effort is set only in the settings file (`[assistant] effort`), not in the window.
- Windows and macOS: not built, as the owner asked. Off Linux, ending Claude Code cannot yet find what it started (that comes from `/proc`).

## What only the owner can give

1. **A key for any service the owner wants**, entered in Settings, Assistant, to ask one question through it, and, with that service chosen under Settings, Dubbing, Who translates, to dub a minute of a film through it.
