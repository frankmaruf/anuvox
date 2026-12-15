# Anuvox design: "Quiet Cinema"

Mockups for the owner's approval before M2 is coded (FR-UI-004). They are drawn in Slint, the real toolkit, so approved screens become the real interface.

Render all screens: `cargo run --release -- FOLDER_WITH_STILLS OUTPUT_FOLDER` (stills named `f154.png` and so on, see `src/main.rs`). Film stills are never committed.

## Rules

- **The film is the interface.** Controls float, then disappear. Panels push the film aside and never cover it.
- **One accent.** Amber means exactly three things: progress, what is switched on, and the voice. Nothing else is coloured.
- **The voice wave** is the signature: in the dub button it moves only while a dubbed voice speaks, and on the seek bar it shows how far the dub is ready.
- **Plain words.** "A voice for every speaker", not "diarization". Every setting says in one line what it does.
- **Nothing is cut off.** Text wraps; a transcript never ends in "…".

## Tokens (`ui/theme.slint`)

| Token | Value |
| --- | --- |
| Accent | `#ffb224` |
| Canvas, panel, raised | `#000000`, `#0f0e0d`, `#1b1a18` |
| Glass | `#100f0e` at 76 % over a blur of the film, menus 84 % |
| Text | white at 94 %, second level 66 % |
| Grid, corners | 8 px; 28 px for the island, 12 to 22 px inside |
| Type | Inter 13, 15, 19, 30 px; Noto Sans Bengali, Devanagari, CJK |
| Motion | 160 ms ease-out, none when the system asks for reduced motion |

Contrast was calculated for the worst case, glass over a pure white scene: main text at least 7.7:1, second level at least 4.7:1 (WCAG AA asks 4.5:1). The first version with 62 % glass failed this with 3.4:1.

## For M2

- Slint has no setting for figures of equal width, so the time display needs fixed digit cells, or it will jitter.
- The blur here is made once per still. Over moving film it becomes a shader on mpv's picture (gate item 2 in M0-results.md).
