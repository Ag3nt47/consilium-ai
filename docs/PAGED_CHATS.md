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

The Rust tests in `log_pages.rs` compare reading in parts with reading the whole log, including damaged lines, deleted messages and incomplete final lines.

## Browser check

Run from a checkout with the development dependencies, Playwright and Chromium installed. To use an existing Chromium executable, set `CONSILIUM_CHROMIUM` to its full path. For example, on Linux or macOS run

```sh
CONSILIUM_CHROMIUM=/path/to/chromium node scripts/check-paged-chats-ui.mjs 1000
```

The optional count defaults to 6,000 and accepts 241 through 50,000. The script uses the Vite development server on loopback. It starts with a loaded demo window and generates the test messages before each click. It opens a whole conversation first, then a paged one. The JSON output includes one sample per mode, in milliseconds from the click.

- `firstVisibleMs` marks the first animation frame where a new message row intersects the transcript viewport. This measures layout, not the moment the display shows the pixels.
- `fullHistoryMs` marks the first frame where the drawn window and the count of earlier entries account for the full history. The window still renders only the newest messages. Both milestones can fall in the same frame.
- `reads` counts the simulated history transfers. The demo copies each requested range through JSON in memory. The first page contains 240 events and later pages contain up to 2,000. The desktop reader uses byte offsets instead.

The check verifies contiguous ranges and the order of the rendered messages, including after expanding the transcript. A separate pass holds back older messages until the reader scrolls up. It checks that the same message stays at the same height within two pixels. This deliberate wait and all post-load button clicks are excluded from the measurements.

These timings include browser scheduling and rendering, and can vary with machine load and cache state. They exclude app startup, disk access and native IPC. They have no pass/fail threshold and cannot establish a desktop speedup.

### One local browser run

With 1,000 simulated messages, the complete log took 5,328 ms to the first visible row and full history in one transfer. Paged mode took 10,139 ms to the first visible row and 11,415 ms to account for all messages in two transfers. In this run paging was slower. The development server ran under concurrent build and test load and logged ResizeObserver warnings. Playwright reported no page errors. Counts and the newest 360 messages agreed, and the separate scroll check passed.

This measures more than the JavaScript merge benchmark in the upgrade ledger. Compare repeated runs in a packaged desktop app before changing the default. Paging remains opt-in.

## Native log reader

Measured on the Linux build machine, unoptimised, reading and checking the log
(`what_opening_a_long_conversation_costs`):

| Messages | Whole | First part |
|---|---|---|
| 5,000 (13 MB) | 463 ms | 38 ms |
| 20,000 (52 MB) | 1.5 s | 32 ms |

These are not the times of the released app, which is an optimised build.
