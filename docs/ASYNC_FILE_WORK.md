# File and process work away from the answers

Every conversation's answers run on a few shared threads. Work that waits for a file lock, a large
file or a program held such a thread, and with it every other answer. These now run on threads made
for waiting (`spawn_blocking`):

| Work | Where |
|---|---|
| Taking a task from the shared board (`reserve_work`) and its admission lock | `engine.rs` |
| Recording what an answer did to the board | `council.rs`, `update_tasks` |
| Building the text an AI reads (`local_transcript`, `cli_transcript`) | `engine.rs` |
| Reading the board for a handoff and for a mission | `engine.rs`, `mission.rs` |
| Checking Auto-run approvals and continuing after a timer or a quota reset | `engine.rs` |
| Auditing the shared board after a change outside an AI turn | `engine.rs` |
| Reading conversation files when the watcher starts and on each subsequent pass | `engine.rs` |
| Checking the previous worker, saving the launch record and starting its program | `worker_program.rs` |
| Switching a local model off | `council.rs`, four places |

A turn still ends only after its models are switched off. The watcher waits for one pass to finish
before starting another, so a slow disk cannot queue overlapping reads. Tests hold an external
board lock, a conversation lock or a model and check that other work on the same thread continues.
If a linked computer adds a message during startup, the watcher checks that log again on its first
pass. A test adds a message during the initial read and checks that unchanged chats stay quiet.

Opening a conversation also read its log twice; it now does that only when a command's outcome was in
question.
