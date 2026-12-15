# Changed copies of other people's code

Kept as few and as small as possible. Each entry says what was changed and when it can go.

## smithay-clipboard 0.7.3 (MIT)

Slint uses it for copy and paste under Wayland. Added: `BEFORE` in `src/lib.rs`, a function that is called with the connection before the clipboard registers itself. Nothing else is changed; `examples/` is left out.

**Why:** KDE tells only the *first* listener of a program about files dragged over its window. That was the clipboard, which ignores files, so Anuvox's own listener (`crates/anuvox-app/src/drop.rs`) never heard of them.

**Can go** when Slint reports dropped files under Wayland itself. winit 0.31 reworks this; Slint 1.19 uses winit 0.30. Check with `tools/hidden-screen.sh tools/drop-check.sh`, which drags real files onto the window.
