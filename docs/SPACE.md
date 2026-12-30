# The 3D view

Open it from the Control Room, or with `?space=1` in the browser demo. It draws three things:

| View | From |
|---|---|
| Architecture | The source files of the project folder and which file uses which (Rust, TypeScript, JavaScript, CSS, Python), found by reading their import lines |
| History | The commits of the Git repository, newest first, one track for each line of work |
| Debate | The messages of this conversation, by speaker and in order, with who answered whom |

Nothing in the project is changed or run. A very large project is cut, and the view says how much
was left out. Imports made while a program runs cannot be seen by reading and are missing.

No headset is needed. Drag to turn, scroll to come closer, click to choose; or use the arrow keys,
+ and -. Everything drawn is also in a list with a search field, for a keyboard or a screen reader.

Where the window offers WebXR, "View in the headset" (and "Place it in the room" for a see-through one)
appears. A controller points and its trigger chooses, the grip carries the drawing, the stick turns
it. Many windows offer none, the app's own on macOS among them, and the panel then says so.

**Tried:** three themes in Chromium, and a session with a headset played by a script, with both eyes,
a pointer and a trigger (`node scripts/check-space-ui.mjs`). **Not tried:** a real headset, the see-through view,
and carrying with the grip.
Code: `src-tauri/src/spatial.rs`, `src/features/space/`.
