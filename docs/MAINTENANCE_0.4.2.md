# Maintenance 0.4.2: plan and record

Performance, bugs, known issues and seams only. No features, no redesign, no change to a saved
format or a message between computers. A seam is rewritten where tests can hold its behaviour
still; otherwise it is patched. Base: `674ad3d`.

Status: **Phase 1 and 2 in progress. No app code has been changed.**

## Phase 1: baseline

Shared cloud machine, 4 cores, Linux, with a video render running beside it. "Before" and "after"
are taken the same way: `cargo test --release --lib hot_path_cost -- --ignored --nocapture`.

| Measured | Before | After |
|---|---|---|
| Code the window loads at start | 1,181,131 bytes (367,719 gzipped) | |
| GitHub's checks, last 200 runs | 121 passed, 18 failed, 60 cancelled | |
| Hot paths | building | |

## Phase 2: findings

"Read" means confirmed in the code by a second look. "Reproduced" is added when a test fails
without the fix; nothing is patched before that.

### Saved data and sync

| # | Fault | Root cause | State |
|---|---|---|---|
| S1 | After a crash during a save, the next message is lost; a cut inside a multi-byte character makes the whole conversation read as empty | `store.rs` appends without closing a torn last line, and reads the log as one text | read |
| S2 | A torn last line in the replay ledger stops everything a linked computer sends, silently and for good | `peer_protocol.rs` writes an entry in many small writes and refuses the whole ledger | read |
| S3 | An unreadable `mirrors.json` is replaced by an empty one | `peer_sync.rs`: every error means "none"; saved without a flush | read |
| S4 | An unreadable or newer `council.json` is replaced by defaults at start | `config.rs`: every error means "defaults", then a save follows | read |
| S5 | A read error on `link.json` makes a new identity and forgets every pairing | `link.rs`: every error means "new" | read |
| S6 | Saving one API key can erase the others | `apiagent.rs`: every error means "none" | read |
| S7 | Adding a custom AI can erase the list | `customai.rs`: as S6 | reported |
| S8 | An AI's note replaces a memory file the person saved in another encoding | `memory_bank.rs`, `memory.rs`: as S6 | read |
| S9 | Deleting a message can bring back those deleted earlier | `store.rs`: as S6 | reported |
| S10 | `messaging.json` is written in place, and a save can start from defaults | `bridge.rs`, `messaging_save` | reported |
| S11 | AIs switched off come back on | `switched.rs`: as S6 | reported |
| S12 | A mission file, a pending reassignment or council memory can be empty after a power cut | saved without a flush | reported |
| S13 | A linked message that could not be saved here says nothing | `peer_sync.rs`: the error is dropped | reported |
| S14 | An unreadable task board counts as "no open tasks" when a mission is checked | `tasks.rs` `load` | reported |
| S15 | `mirrors.json` is rewritten whole for each received message | grows with every message ever filed | known, measured before |

Two causes cover most of them:

- **A. "Unreadable" is taken for "empty", and is then saved over the good file.** Rewrite the seam:
  one load that answers missing, good or unreadable, and one save. Each caller changes a few lines.
- **B. One line added to a log.** `link.rs` already repairs a torn last line. Share that, and read
  logs line by line.

Policy: **fail-safe** for every write and for what a decision rests on (refuse, keep the file, say
so). **Fail-forward** for reading a log (skip the bad line) and for display.

### AIs, programs and network

| # | Fault | Root cause | State |
|---|---|---|---|
| N1 | A stopped Ollama is never noticed, so it is not started and the council keeps asking it | `apiagent.rs` looks for words the network library does not print | read |
| N2 | A command that prints without end fills memory | `runcmd.rs` collects everything, then shortens it | read |
| N3 | A command that starts a background program "runs" for 10 minutes, and its output is lost | `runcmd.rs` waits for the pipes, not for the program; a timeout returns nothing | read |
| N4 | On Windows, what a command started can survive Stop and the time limit | the shell is killed before its tree is walked | read; needs GitHub's Windows machine |
| N5 | A letter cut across two reads is damaged in live output, including a command shown for approval | `agents.rs` decodes each piece by itself | read |
| N6 | A broken connection is reported as "unreadable reply" | `api_stream.rs` turns a failed read into an empty answer | read |
| N7 | Memory grows while a program an AI left running keeps printing | `agents.rs` keeps storing after the turn | read |
| N8 | Windows auto-follow can wait forever for GitHub | `follow.rs` client has no time limit | read |
| N9 | A local model that ran out of time is asked again with a full new limit | `apiagent.rs` retries every failure | read; retry is deliberate for other failures |
| N10 | A paired model host that disappears leaves the asker waiting up to 15 minutes | `peer_model.rs` does not watch the session | reported |
| N11 | "Run with a time limit" can wait forever after the program ended | `ci.rs` reads the pipes outside the limit | read |
| N12 | Several web answers are read without a size limit | no shared bounded read | read in part |
| N13 | A listener can spin at full CPU when the app runs out of open files | no pause after a failed `accept` | read |
| N14 | Several time limits stop only the first program, not what it started | ten copies of "run a program", each missing something | reported |

- **C. Running a program once** (N2, N3, N4, N11, N14). Rewrite: one runner with its own process
  group, both pipes read at once with a limit, a short grace after exit, the tree stopped while its
  parent is alive, and partial output returned. Long-lived programs keep their own, tested code.
- **D. Reading a web answer** (N6, N12). Patch: one bounded read. The clients stay separate; their
  settings differ on purpose.

Policy: **fail-safe** for commands (a cut is marked, "stopped" means stopped, the exit code is
true). **Fail-forward** for a stopped local server, auto-follow and listeners.

### Window, scripts and open issues

| # | Fault | Where | State |
|---|---|---|---|
| W1 | Delete can remove another conversation than the one it was opened for | `App.tsx` `confirmDelete` is a yes/no, not an id | see below |
| W2 | An automatic screen update can reload over an unsaved workspace edit | `App.tsx`, `auto-ui-apply.mjs` look only at the focused box | see below |
| W3 | A reconnect switches the chat and drops attachments and workspace edits | `App.tsx` reconnect focus | see below |
| W4 | The scheduled cleanup deletes ignored files, such as `.env`, in finished worktrees | `clean-worktrees.mjs` does not ask Git for ignored files | reproduced |
| W5 | Full Capacity Mode from the palette can use an old project folder | stale list in `App.tsx` | see below |
| W6 | The snapshot before Update Now counts files it did not copy | `safety.rs` reads Git's quoted names, drops copy errors | names reproduced |
| W7 | Two busy checks can take each other for a running turn | `store.rs` `probe_turn_lock`; pull request 699 | reported |
| W8 | Text typed meanwhile is replaced when a send fails or a card fills the box | `App.tsx`; part of 686 | reported |
| W9 | Two quick Enters can send twice and make two chats | `App.tsx` `send` | reported |
| W10 | An interrupted `install.sh` leaves no working app | writes over the installed one | reported |
| W11 | The installers hide failure and skip the checksum | `install.sh`, `install.ps1` | silent exit reproduced |
| W12 | A release tag can point at an older commit than its installers | `release.yml` publishes without a target | reported |
| W13 | A choice on the HUD that was not sent still shows as chosen | `SceneChip.tsx` | reported |
| W14 | Command output can count as an answer on a card | `genui.mjs`; part of 697 | reported |
| W15 | New chat, clear folder and attach can fail with no message | `App.tsx` | reported |
| W16 | `npm run update:offline` cannot start on Windows | `offline-update.mjs` runs `npm` without a shell | needs Windows |
| W17 | A failed build loses the identity of the staged update | `stage-update.mjs` deletes the stamp first | reported |
| W18 | A linked computer's command report wakes unrelated AIs here | `engine.rs` `from_linked`; part of 654 | reported |
| W19 | The workspace 3D preview keeps graphics contexts and never stops drawing | `WorkspaceModel.tsx` | reported |
| W20 | The workspace pane re-reads its file every second while hidden; three update checks read files on the window's thread | `ProjectWorkspace.tsx`, `lib.rs` | not measured yet |

- **E. Sending from the window** (W8, W9, W13, W15). Small rewrite: one `deliver()` that owns the
  "already sending" guard, what is put back, and the error. Tests first.
- **F. "May I interrupt?"** (W1, W2, W3). Patch: one rule, used by the update and the reconnect.

Deferred, with the reason: 698/701 (a project page can reach the network: a security item, too large
for this release, listed as an open risk), 534 (adds a field to messages between computers), 696
and 320 (new behaviour), 500 (the rest needs a Windows run). 333, 362, 363 and 626 look fixed
already; closing them is the owner's decision.
