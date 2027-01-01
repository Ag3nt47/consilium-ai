# How the record of linked conversations is saved

`link/mirrors.json` in Consilium's data folder says which conversation here belongs to which one
on a linked computer, and which messages have already been filed. Until 0.5.13 the whole file was
written again twice for every message that arrived, so each message cost more the longer two
computers had been linked.

Now a message adds a line.

| File | What it holds |
|---|---|
| `mirrors.json` | A checkpoint: the whole state, in the same form as before, plus one key (`journal`) that names the journal that goes on from it |
| `mirrors.journal.jsonl` | One line for each save since then: which entries came and which went |
| `mirrors.before-journal.json` | The file as the last release without a journal left it. Made once, never read |

Only the two sets that grow with every received message (`filed`, `chat_relayed`) go into the
journal. A change to anything else writes a checkpoint at once, so the task board and
`npm run sync:check`, which read `mirrors.json` by themselves, see it as before.

A new checkpoint is also written after 512 lines, when no message has arrived for ten seconds, and
when the app ends.

## What survives what

| What happens | What the next start finds |
|---|---|
| The power goes during a line | The state before that line. The save had not finished, so the message is still in the inbox and is offered again |
| It goes between a checkpoint and the first line after it | The checkpoint. The old journal has another name and is left out |
| The journal cannot be written | That save writes the whole of `mirrors.json`, as every save did before |
| `mirrors.json` is removed or replaced while the app runs | The next save writes it whole |
| A whole line of the journal is damaged, or a later release wrote it | Sync pauses and says so; both files stay as they are |

## Going back to an earlier release

No step by hand is needed. An earlier release reads `mirrors.json`, ignores the new key, and never
opens the journal. After Consilium has ended normally, or has been quiet for ten seconds, the
journal holds nothing the file does not, so nothing is missing.

After a hard stop in the middle of traffic an earlier release misses what was filed since the last
checkpoint, 512 saves at most. It can then file those messages a second time from its inbox. It
loses none. When this release comes back it takes the file the earlier one saved as the truth.

## Cost

`cargo test --release --lib peer_sync::save_cost_tests -- --ignored --nocapture` measures it. In an
unoptimised build on the Linux build machine, one more message from a linked computer took:

| Messages filed so far | One more message | A new linked conversation (writes the checkpoint) |
|---|---|---|
| 5,000 | 1.0 ms | 16 ms |
| 20,000 | 1.3 ms | 61 ms |
| 100,000 | 1.6 ms | 316 ms |
| 500,000 | 3.2 ms | 1.6 s |

Before the journal, every message paid for whole-file writes like those in the last column.

What still grows: the state in memory, and the checkpoint itself.

Code: `src-tauri/src/mirror_journal.rs`. Tests: `src-tauri/src/peer_sync_journal_tests.rs`.

## Check the local listener

Run `npm run sync:check -- --json` to inspect saved state and the local listener. The doctor reads the first line from loopback port 8470, up to 256 bytes within 750 ms. It sends no pairing data or application messages. The `listener` field distinguishes a PeerLink greeting (`peerlink`), an open port without that greeting (`occupied`), a refused connection (`closed`) and an inconclusive check (`unavailable`). A greeting alone cannot authenticate another computer or confirm which profile owns the port.

`npm run sync:repair` only tries to start the installed app for a closed port with an enabled default profile and saved peers. For a custom profile, start the app with that profile yourself. The doctor honors the app’s `CONSILIUM_DATA` override before the older `CONSILIUM_DATA_DIR` option. It leaves queues, keys and journals untouched.

`node --test tests/peer-sync-doctor.test.mjs scripts/peer-sync-doctor.test.mjs` checks synthetic loopback services and disposable saved state. An installed recovery test during a real link stall is still pending.
