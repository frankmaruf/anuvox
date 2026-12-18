# Anuvox M5: The assistant and providers

**State 2026-12-19: built, not accepted yet.** New since M4: a database table (conversations) and two settings sections (`[assistant]`, `[[providers]]`). The panel answers questions about the film through Claude Code, through Anthropic's API or through any service that copies OpenAI's API, and a conversation goes on when the backend, the model or the Claude profile changes. Everything was tested with stand-ins only: no account, no key, no cost. Accepting M5 needs two things only the owner can give (below).

## For the owner to try

1. Open a film and press the speech bubble at the top right, or Ctrl+K. Ask "Who is speaking now?". With nothing else set, Claude Code answers with the Claude profile that translates.
2. Under the question box choose another backend, model or Claude profile; the next question goes there, and is told what was said before.
3. **Ask first** (the usual), **Read only**, or **Trusted for now** (chosen twice, for this run of Anuvox only; with words from the film in the conversation, writing, commands and the internet still ask). When Claude Code wants to write a file, run a command, go on the internet or read outside the allowed folders, a card shows the whole file, command or address with *Allow once* and *Refuse*; the panel opens for it by itself.
4. Settings, Assistant: add a provider (Anthropic, OpenAI, DeepSeek, Moonshot, OpenRouter, Ollama on this computer, from `crates/anuvox-core/presets/providers.toml`), paste its key and press Enter. The key goes into the system keyring, never into the settings file, and is shown only by its last four characters. Removing the provider removes its key. A key is sent only over `https://`, or to a server on this computer.
5. Settings, Assistant: folders the assistant may read besides the film's transcript.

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
| FR-SEC-004 | Services with a key get one tool, the transcript, which only reads |
| FR-SEC-005 keys | System keyring only (`keyring` 4: Secret Service on Linux). Without a keyring nothing is kept, and Anuvox says so |
| FR-SEC-006 privacy text | Says what a question sends, and to whom, and that Claude Code keeps its own copy of each conversation in the profile's folder, which "Forget" here does not remove |

## Design

- **Claude Code inherits nothing from the profile** (`--safe-mode`): S-3 saw the profile's hooks and connectors load, and with words from a film in the conversation a connector that reaches out is a way out for them. It works in a folder of its own that holds only the film's transcript, because reading inside its folder asks nobody.
- **The assistant runs on a thread of its own beside the studio**: questions, decisions and stops in; pieces of answers, tools at work, wishes and ends out. The settings are read for every question. It starts at the first question; the window follows it only while the panel is seen or an answer comes, so watching costs nothing extra (paused: 1.3 s of processor in 30.7 s, start included).
- **A stop ends Claude Code with everything it started**, a command that still runs included: they share a process group of their own.
- **An answer about a film that is no longer open is stopped**, so a wish of it is never left waiting unseen.
- **Ollama and other local servers** whose model cannot use tools are asked again without the transcript tool, and the model is told it cannot read the transcript.
- **Supported Claude Code**: 2.1.346 (S-3) to 2.1.352 (all flags checked against the real program on 2026-12-18, with no login and no input: accepted; a bad value is refused). The event stream is read by type; unknown events and fields are ignored.

## Checked

- 231 automated tests (without the libmpv build of the player tests). Stand-ins: `tools/stand-ins/claude` (assistant mode, needs `jq`: answers, sessions, a wish to write, an instruction spoken in the film, an unknown tool, an unknown request, slowness, errors) and `anuvox_llm::stand_in` (both APIs with their model lists, one known key).
- Anuvox's relay, against the stand-in, at every level: an instruction spoken in the film that makes the model want to write a file writes nothing without a yes. That the real program keeps to Read only and to the rules is S-3's finding on 2.1.346, to be confirmed on this version.
- A stop leaves no command running that Claude Code had started (the test fails without the process group).
- A sentinel key with the log at TRACE: it reaches the service and appears in no log line, not in the settings file, not in the database.
- A keyring, on a private session bus with a home of its own (gnome-keyring started there; the owner's KWallet was not touched or tried): lookups in 75 ms, a save to a locked keyring fails at once with the plain message, no hang in the assistant's thread.
- The window walk-through: 107 steps, 0 failed. Among them: keys of the film typed into the question box (q, m, f, space, Up, Ctrl+V) quit, mute, enlarge and open nothing; a key entered in the settings goes to the keyring and not into the file, and a wrong one is reported without being shown; a change in the settings shows in the panel at once; another backend in the middle of the conversation; a wish that reopens the closed panel; a refusal.

## Not done yet

- **Acceptance with the real backends** (the two asks below).
- FR-AI-006: translation through a provider instead of Claude Code. The interface is ready for it.
- S items: player tools for the assistant (FR-AI-003, FR-CC-006), tokens and cost per conversation (FR-AI-007).
- Folders whose name has a space, comma or bracket are refused until the real program has shown how its rules read them.
- The "local only" switch (FR-SEC-006) comes with M6.
- Anthropic's server-side fallback after a refusal is not switched on; a refused question says so and another model can be chosen.
- The effort is set only in the settings file (`[assistant] effort`), not in the window.
- Windows and macOS: not built, as the owner asked.

## What only the owner can give

1. **About ten short Claude Code calls with the `haiku` model on a profile the owner names**, to confirm on the real program: the stream's shape, going on with a session, each of the three levels inside and outside an allowed folder, a folder with a space in its name, an instruction spoken in a film, a stop during an allowed command, and a stop in the middle of an answer followed by going on. Until then, the Claude Code backend has met only a stand-in.
2. **A key for any service the owner wants**, entered in Settings, Assistant, to ask one question through it.
