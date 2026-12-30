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
| Switching a local model off | `council.rs`, four places |

A turn still ends only after its models are switched off. Two tests hold the board's lock or a model
from outside and check that something else on the same thread goes on meanwhile.

Opening a conversation also read its log twice; it now does that only when a command's outcome was in
question.
