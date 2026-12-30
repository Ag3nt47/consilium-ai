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
