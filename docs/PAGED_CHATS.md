# Opening long conversations in parts

With the switch on (Settings, Application, "Open long conversations in parts"; off by default) a
conversation opens with its newest messages. The older parts are read one after another while the
window stays usable, and are added together. Then the window has exactly what it has without the
switch. Code: `src-tauri/src/log_pages.rs`, `src/features/paged-chats/`.

- A part is read from the end of the log, so the first one costs the same however long the
  conversation is: at least 240 messages from the last 256 KB, never much more than 4 MB.
- A place in the log is the byte where a part begins. The log only grows at its end, so that stays
  right while new messages arrive. A place that is not behind a line end is refused.
- If any part cannot be read, the whole conversation is loaded as before.
- Commands with an unknown outcome are looked for in the background; what is found arrives as notes.
- Until the older parts are there (moments), a request or card older than the first part is not
  shown yet. Nothing is approved or sent from what is missing.

Tests: random logs with damaged lines, deleted messages and torn ends give the same messages in parts
as whole (`log_pages.rs`), and `node scripts/check-paged-chats-ui.mjs 20000` opens both ways in a
browser and checks that nothing is missing and the view does not move.

Measured on the Linux build machine, unoptimised, reading and checking the log
(`what_opening_a_long_conversation_costs`):

| Messages | Whole | First part |
|---|---|---|
| 5,000 (13 MB) | 463 ms | 38 ms |
| 20,000 (52 MB) | 1.5 s | 32 ms |

These are not the times of the released app, which is an optimised build.
