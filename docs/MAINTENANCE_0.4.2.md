# Maintenance 0.4.2: report

Performance, bugs, known issues and seams only. Base: `674ad3d`. The plan it followed, with the
finding, cause, severity and way back of every item, is kept below as an appendix.

## 1. Executive summary

48 of 49 findings are fixed, each at its cause. S15 is measured and left as it is (part 5).

**Scope.** No feature, no redesign, no new saved format, no new or changed message between
computers. A computer on 0.4.1 and one on 0.4.2 work together, and 0.4.1 opens everything 0.4.2
saves. Three seams were rewritten because tests could hold their behaviour still: reading and
saving small files (`saved.rs`), running a program to its end (`one_shot.rs`), and sending from the
window (`deliver.mjs`). Everything else is a patch.

What a person can notice, all of it a repaired fault:

- A damaged settings file is set aside as `<name>.unreadable`, and a note says so.
- A command that starts a server in the background ends in about 2 seconds, not after 10 minutes.
- A command that ran out of time shows what it had printed.
- A reconnect or an update no longer moves the window while something is unsaved or unsent.

### Before and after

Shared cloud machine, 4 cores, Linux, with other work running beside it, so both optimised versions
were run in turn, three times each. The middle of the three is shown, in milliseconds. "Before" is
`674ad3d`. To repeat: `cargo test --release --lib hot_path_cost -- --ignored --nocapture`.

| Measured (p50 / p95 / p99) | Before | After |
|---|---|---|
| Append to a chat of 5,000 messages | 0.27 / 0.47 / 0.70 | 0.33 / 1.06 / 4.20 |
| Read that chat | 5.11 / 6.65 / 9.23 | 5.16 / 5.84 / 9.15 |
| Build a cloud AI's transcript from it | 31.1 / 40.6 / 44.0 | 30.8 / 33.8 / 38.5 |
| Build a local AI's transcript from it | 31.7 / 35.9 / 49.3 | 31.5 / 34.7 / 40.9 |
| List 31 chats | 0.11 / 0.14 / 0.15 | 0.12 / 0.13 / 0.13 |
| What waits for the person, after a message | 28.1 / 47.0 / 49.0 | 24.4 / 32.9 / 37.0 |
| What happened while away | 14.5 / 16.5 / 17.0 | 14.7 / 18.9 / 22.0 |
| Search every chat | 18.4 / 22.3 / 22.7 | 16.0 / 18.7 / 19.0 |
| Read a board of 400 tasks | 1.33 / 1.47 / 1.70 | 1.29 / 2.10 / 2.16 |
| Change one task on it | 6.4 / 12.1 / 15.0 | 5.5 / 11.7 / 12.8 |

These are the same within what the machine varies by: nothing here got faster, and nothing slower
that can be told apart from noise. No path a person waits for was slow enough to justify a rewrite
for speed. What improved is what grew without end or ran for nothing:

| Measured | Before | After |
|---|---|---|
| Most memory while a command prints 300 MB (before: the same code without its limit) | 635 MB | 69 MB |
| The same, by a program an AI left running after its turn | 347 MB | 64 MB |
| A command that starts a server in the background | 10 minutes, output lost | about 2 seconds |
| Workspace 3D view, draw calls in 1.5 s: standing still / hidden | 73 / 90 | 0 / 0 |
| Graphics contexts kept after opening and closing 21 models | 16 | 0 |
| Reads by a hidden workspace pane in 3 s | 3 | 0 |

It costs: the app takes 3 to 5 MB more memory, saving the record of shared conversations is a few
milliseconds slower because it is now flushed (20,000 messages: 17 to 22 ms for each one filed),
and the window loads 1,188.9 kB of code at start where it loaded 1,181.1 kB, part of which is
0.4.1's card about Ollama.

GitHub's checks, last 200 runs before this release: 121 passed, 18 failed, 60 cancelled. There
is no figure for errors in use: Consilium sends none. One Windows
test gave PowerShell 20 seconds to start and failed once on this release; it now waits up to 120.

## 2. Joints and their failure policy

Fail-safe: refuse, keep the last good state, say so. Fail-forward: go on with less, and mark it.

| Joint | What changed in its contract | Policy | Fallback |
|---|---|---|---|
| Settings, keys, custom AIs, messaging, rule books, voices, auto-run, stopped AIs (`saved.rs`) | One load with three answers: missing, unreadable now, not understood. One flushed, atomic save. | Fail-safe to write, fail-forward to show | Unreadable now: the change is refused. Not understood: the old bytes are kept beside the new file. |
| Deleted messages, memory files | As above, and never replaced | Fail-safe | The change is refused with the reason |
| Which conversation belongs to which on a linked computer (`mirrors.json`) | Ten short retries, then no filing and no saving | Fail-safe | Sync pauses and says why. What arrives stays in the inbox. |
| Pairings (`link.json`) | Only a missing file means "new" | Fail-safe | The link does not start; the file is not touched |
| Conversation, inbox and replay logs | One append: a torn last line is removed first, a failed write is taken back | Fail-safe to add, fail-forward to read | A damaged line costs itself |
| Task board, when a mission or a check rests on it | An unreadable board is an error, not an empty one | Fail-safe | The mission report lists it as not checked |
| Commands and other programs (`one_shot.rs`) | One result: exited, out of time, stopped or too much, always with the output so far | Fail-safe | The whole process group is ended; a cut in the output is marked |
| Web answers (`web_answer.rs`) | Broken off, too large and unreadable are three errors | Fail-safe | Never read as an empty answer |
| Local model server | A refused connection is told apart from a slow one; one deadline for all tries | Fail-forward | One more try in the time left; the card from 0.4.1 |
| Model on a paired computer | Given up after 90 seconds without a connection | Fail-forward | The host is told to stop; the person can choose another |
| GitHub, for auto-follow | 15 seconds to connect, 30 for each question | Fail-forward | The usual retry |
| Listeners | A pause after a failed accept | Fail-forward | Goes on when files are free again |
| Window to engine (`deliver.mjs`) | A key for each action: a second click joins the first | Fail-safe | Text goes back in the box, above what was typed since |
| "May the window move now?" (`may-interrupt.mjs`) | One rule for updates and reconnects | Fail-safe | A message instead of a jump |
| A linked computer's command report | Shown, wakes nobody here | Fail-safe | None needed: its own computer goes on with it |
| Turn lock | Checks share it, a turn owns it | Fail-safe | "Cannot tell" is its own answer |
| Staged updates, snapshots, installers | Swapped in whole, the old one put back on failure | Fail-safe; the snapshot is fail-forward | The installed copy stays. A file not copied is named. |

Already in place and kept: signed, versioned packets with a replay check, capability lists between
computers, and permission checks on every command.

## 3. Patch log

The symptom and cause of each item are in the appendix under the same number.

| # | Fix | Regression test |
|---|---|---|
| S1 | One append that removes a torn line first; logs read line by line, as bytes | `s1_*` (2), `a_log_cut_at_any_byte_takes_the_next_line_whole` |
| S2 | One write for each entry; a damaged entry is skipped, a read error is an error | `s2_a_torn_ledger_line_does_not_stop_a_linked_computer` |
| S3 | Never started anew; sync pauses and says why | `s3_unreadable_mirrors_pause_sync_and_are_kept` |
| S4 | Busy: refused. Damaged: set aside. | `s4_*` (2) |
| S5 | Only a missing file makes a new identity | `s5_*`; passes without the fix too, so this fault is confirmed by reading only |
| S6, S7, S10 | The shared load and save | `saved_tests.rs` (5); the three callers have no fault test of their own |
| S8 | Refused, with a note | `s8_a_memory_file_in_another_encoding_is_left_alone` |
| S9 | Refused | `s9_deleting_a_message_never_brings_back_another` |
| S11 | The shared load and save | `s11_an_unreadable_list_of_stopped_ais_is_kept` |
| S12 | Flushed before it replaces the old file | none: a power cut cannot be made here |
| S13 | Said once in a run, without quoting what was sent | `a_problem_is_told_once_until_it_is_settled` |
| S14 | A checked load where a decision rests on the board | `s14_an_unreadable_board_is_an_error_where_it_decides` |
| N1 | In 0.4.1 | `n1_a_stopped_server_is_recognised_and_a_slow_one_is_not` |
| N2 | 4 MB kept of each output, start and end | `an_endless_printer_fills_no_more_than_its_limit` |
| N3, N11 | Output is read for 2 seconds after the program ends | `n3_*` (2), `a_program_left_behind_*` (2) |
| N4, N14 | The tree is ended while its parent lives | `a_stop_ends_what_the_program_started_and_keeps_what_it_printed`, `a_cancel_ends_what_the_trainer_started_too` |
| N5 | Half a letter waits for the rest | `a_command_shown_for_approval_is_whole_when_a_read_ends_inside_a_letter` |
| N6, N12 | One bounded read | `an_answer_that_breaks_off_*`, `an_endless_answer_is_given_up_at_the_limit` |
| N7 | Read on after the turn, not kept | `after_the_turn_a_pipe_is_read_on_and_nothing_more_is_kept` |
| N8 | Time limits | `a_silent_github_is_given_up` |
| N9 | No second try after a time-out | `a_local_model_that_ran_out_of_time_is_not_asked_again` |
| N10 | The connection is watched | `a_host_that_stays_away_is_given_up_and_told_to_stop` |
| N13 | A pause | `a_listener_that_cannot_accept_pauses_and_then_goes_on` |
| W1 to W3 | The dialog keeps its conversation; one rule before the window moves | `tests/may-interrupt.test.mjs` |
| W4 | A worktree with ignored files nothing makes again is kept, with the reason | `tests/clean-worktrees.test.mjs` (3) |
| W5, W8, W9, W15 | `deliver()`, and the missing dependencies of the palette | `tests/deliver.test.mjs` |
| W6 | Real file names, real counts, failures named | `new_files_with_unusual_names*`, `a_new_file_that_could_not_be_copied*`, `two_projects_with_one_name*` |
| W7 (pull request 699) | Checks share the lock | `checks_at_the_same_moment_do_not_take_each_other_for_a_turn` |
| W10, W11 | Checksum, a check of the new copy, then a swap | `tests/installers.test.mjs` |
| W12, W16, W17 | The tag names its commit; npm starts through the shell on Windows; build and stamp move together | `tests/put-in-place.test.mjs` |
| W13 | Not sent is not shown as chosen | `tests/scene.test.mjs` |
| W14 (part of 697) | Only a message that is one action line answers a card | `tests/genui.test.mjs` |
| W18 (part of 654) | Shown, wakes nobody | `a_linked_computers_command_report_wakes_nobody_here` and two more |
| W19, W20 | Drawing and reading stop when nobody can see them | `tests/drawing-loop.test.mjs` |

Faults put in on purpose by these tests: files cut at every byte, damaged and busy files, endless
output, endless and broken web answers, a silent server, a host that goes away, a failing listener,
double clicks, and installers and staging stopped halfway. Duplicate packets were covered before.

## 4. Errors and scripts

| Type | Says | Worth another try |
|---|---|---|
| `saved::Fault::Unavailable(kind)` | The file could not be read this time | yes |
| `saved::Fault::NotUnderstood` | Damaged, or from a later version | no; set aside or refused |
| `one_shot::End` | Exited with its code, out of time, stopped, too much output | the caller decides; nothing is repeated by itself |
| `web_answer::Unread` | Broken off, too large, unreadable | only a broken connection to a local model, once |

A message never quotes a file that can hold keys, or what a linked computer sent. A failed packet
is written to the error log with its id, so it can be followed on both computers.

| Script | Exit codes | Run twice, or stopped |
|---|---|---|
| `install.sh` | 0; 1 with the reason; 129, 130 or 143 when stopped | The installed copy stays until the new one has been checked |
| `install.ps1` | Throws, because `exit` would close the person's window | As above |
| `stage-update.mjs`, `offline-update.mjs` | 0; 1 | The staged build and its name change together, or not at all |
| `clean-worktrees.mjs`, `clean.mjs` | As before | Looks again just before each removal; the preview is as before |
| `release.yml` | Stops unless each download is one exact file | Can be run again for the same version |

Way back: each group is its own commit and can be reverted alone.

## 5. Risks and what was left

- **Not run for real:** the installed app, Windows and macOS desktops, two linked computers, a real
  model server. GitHub's machines run the backend tests on all three systems.
- **Stop on Windows** cannot reach what a program left running if that program had already ended.
- **S15** `mirrors.json` is rewritten for each received message. Ending that needs a new saved
  format, so it needs its own release.
- **Typed errors** were added at the seams above. Most functions still return text; changing all of
  them would trace to no fault.
- **Needs the owner:** 698/701 (a project page can reach the network: a security item, too large for
  here), 534 (a new field between computers), 696 and 320 (new behaviour), 500 (needs Windows).
  333, 362, 363 and 626 look fixed; closing them is the owner's choice.
- **Found and not changed:** "Apply Now" and changing chats by hand drop an unsaved workspace edit
  without asking. On a single computer, command output that contains "@claude" still calls Claude.

# Appendix: the plan

## Phase 2: findings

"Read" means confirmed in the code by a second look. "Reproduced" is added when a test fails
without the fix; nothing is patched before that.

### Saved data and sync

| # | Fault | Root cause | State |
|---|---|---|---|
| S1 | After a crash during a save, the next message is lost; a cut inside a multi-byte character makes the whole conversation read as empty | `store.rs` appends without closing a torn last line, and reads the log as one text | reproduced |
| S2 | A torn last line in the replay ledger stops everything a linked computer sends, silently and for good | `peer_protocol.rs` writes an entry in many small writes and refuses the whole ledger | reproduced |
| S3 | An unreadable `mirrors.json` is replaced by an empty one | `peer_sync.rs`: every error means "none"; saved without a flush | read |
| S4 | An unreadable or newer `council.json` is replaced by defaults at start | `config.rs`: every error means "defaults", then a save follows | reproduced |
| S5 | A read error on `link.json` makes a new identity and forgets every pairing | `link.rs`: every error means "new" | read; the test could not reach it, because the save fails too where the read does |
| S6 | Saving one API key can erase the others | `apiagent.rs`: every error means "none" | read |
| S7 | Adding a custom AI can erase the list | `customai.rs`: as S6 | reported |
| S8 | An AI's note replaces a memory file the person saved in another encoding | `memory_bank.rs`, `memory.rs`: as S6 | reproduced |
| S9 | Deleting a message can bring back those deleted earlier | `store.rs`: as S6 | reproduced |
| S10 | `messaging.json` is written in place, and a save can start from defaults | `bridge.rs`, `messaging_save` | reported |
| S11 | AIs switched off come back on | `switched.rs`: as S6 | reproduced |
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
| N1 | A stopped Ollama is never noticed, so it is not started and the council keeps asking it | `apiagent.rs` looks for words the network library does not print | reproduced |
| N2 | A command that prints without end fills memory | `runcmd.rs` collects everything, then shortens it | read |
| N3 | A command that starts a background program "runs" for 10 minutes, and its output is lost | `runcmd.rs` waits for the pipes, not for the program; a timeout returns nothing | reproduced |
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
| W1 | Delete can remove another conversation than the one it was opened for | `App.tsx` `confirmDelete` is a yes/no, not an id | read |
| W2 | An automatic screen update can reload over an unsaved workspace edit | `App.tsx`, `auto-ui-apply.mjs` look only at the focused box | read |
| W3 | A reconnect switches the chat and drops attachments and workspace edits | `App.tsx` reconnect focus | read |
| W4 | The scheduled cleanup deletes ignored files, such as `.env`, in finished worktrees | `clean-worktrees.mjs` does not ask Git for ignored files | reproduced |
| W5 | Full Capacity Mode from the palette can use an old project folder | stale list in `App.tsx` | read |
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

### Order, reach and way back

| Severity | Items | If left alone |
|---|---|---|
| 1: loses or removes the person's work | S1, S4, S6, S8, S9, W1, W2, W3, W4 | a conversation, keys, notes, a chat, unsaved edits or `.env` files are gone |
| 2: a joint stops, silently or for good | S2, S3, S5, S7, S10, S11, S13, N1, N3, N4, N8, N10, W12, W16 | sync, a pairing, an AI or an update stands still with nothing said |
| 3: grows, spins or misleads | N2, N5, N6, N7, N9, N11 to N14, S12, S14, W5 to W11, W13 to W15, W17, W18 | memory, CPU, or a wrong word on the screen |
| 4: cost only | W19, W20, S15 | a warmer computer |

Reach: groups A and B touch every saved file, so they keep every format and every function's
signature seen from the window. Group C touches every command an AI runs, so the existing command
tests must pass unchanged. E and F touch only the window. Nothing changes a message between
computers, so a computer on 0.4.1 and one on 0.4.2 keep working together.

Way back: each group is its own commit and can be reverted alone. No saved file is rewritten into
a new shape, so 0.4.1 opens everything 0.4.2 saves.

N1 is fixed in 0.4.1, because the card about a stopped Ollama needs it.

Deferred, with the reason: 698/701 (a project page can reach the network: a security item, too large
for this release, listed as an open risk), 534 (adds a field to messages between computers), 696
and 320 (new behaviour), 500 (the rest needs a Windows run). 333, 362, 363 and 626 look fixed
already; closing them is the owner's decision.
