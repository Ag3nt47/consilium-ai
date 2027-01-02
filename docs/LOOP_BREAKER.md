# Loop breaker

Settings, Council: **Stop AIs that go round in circles** (off by default), or the tile **Loop
breaker** in the Control Room. The night shift has a breaker of its own.

After each answer Consilium looks at what happened since you last wrote. It stops the chat, as the
Stop button does, when

- the project's files are the same for the third time, with something else in between;
- the same command failed three times with the same output (numbers are ignored);
- one AI wrote the same answer three times (at least 40 characters).

The note in the chat says which it was and which files change back and forth. Your next message
starts the count again.

## Going back

The panel lists the last 12 states of the files. **Go back to this** puts the project's files back
to one of them. The state before that is added to the list, so it can be undone. Your branch and
staged changes are not touched. Ignored files are not saved.

The states are Git commits under `refs/consilium/` in the project's own repository, which no branch
shows. They are removed when you delete the conversation. A project without Git has none; repeated failures and answers are still noticed.

Code: `src-tauri/src/oscillation.rs`, `src/features/loop-breaker/`. Demo: `?loopbreaker=1`.

## Installed real-model loop

On 2027-01-02, the [installed Linux 0.6.27 trial](https://github.com/Ag3nt47/consilium-ai/actions/runs/53318056566/job/165120074692) on [#1017](https://github.com/Ag3nt47/consilium-ai/pull/1017) at `335dda4914b47bff0c99945af05a8420be6a41dd` verified the exact public tag, DEB and executable. Four native breaker/restore engine files and the native-facing panel match the published tag, main 0.6.28 and the current evidence stack. The isolated test used a private loopback provider, two chat-only roles and fresh CPU contexts of the same Qwen2.5-Coder-0.5B model. A response grammar allowed 4 palettes × 9 counts; model choices were returned unchanged, with the actual peer history. There were no automated commands or personal data.

- The third identical Wren answer stopped the discussion after five posted replies and 19,012 tokens, before the twelve permitted reply slots. A sixth answer was cancelled in flight and did not become a message.
- The hold survived desktop startup and exit. Native UI rollback and undo preserved HEAD, branch and staged caption, and restored the manually changed draft. The exact source journal and Git records were checked.
- A fresh ordinary human message released the hold, reset the counter and produced one new matching answer from each role without replay. This is the bounded repeated-answer path; a real-provider night shift, command-failure loop and general rollback of ignored files were not exercised.

An independent read-only CLI probe found that `--to` rejects custom participant identities before initialization. That limitation is still open and was not bypassed: the fresh question used ordinary Council routing. The previous installed trial also reached the breaker and rollback but failed during that final targeted CLI step. The final exact child passed both the installed discussion and the repeat Phase 18 optimization. Its general CI and CodeQL remain separate.
