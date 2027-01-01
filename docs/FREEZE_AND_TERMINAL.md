# Freeze controls and live terminal

## Freeze controls

The tile **Freeze controls** in the Control Room, also from the live terminal. They need no switch.

- **Interrupt** ends the answer or command box in progress. The AI stays in the chat.
- **Kill** also ends every program the AI started, one by one if it must, and keeps the AI switched
  off in this chat until you start it again. On Linux and macOS it finds programs that had left
  their process group. On Windows it ends the process tree.
- **Restart** ends the selected AI's answer and current background work in this chat.
  **Restart all** does the same for the whole chat. Consilium waits for those runs to finish
  and asks only the AIs whose answers it interrupted. Running command boxes keep going.
  **Start again** still lets you bring back an AI you switched off here.

Background work (workers, specialists and the AIs asked by a trial or a proposed update) is ended by Interrupt all and Kill all, and a worker's job
then waits until you let it go on. To pause a worker job, use its own panel. Restart cancels a current attempt, and the worker's normal retry policy still applies.
A mentor's answer belongs to its chat in the same way. A measurement, an onboarding and a linked vote
belong to no chat: the panel counts them, and only the button for every conversation ends them there.

Each works on one AI, or on all in the chat. Kill also works on every chat at once. After an
interrupt or kill of all, nothing starts there until you write or approve something. A turn that
the terminal command `consilium` runs is asked to stop; its programs are ended by that command.

## Live terminal

Settings, Tools: **Watch the terminal** (off by default). A **Terminal** button then stands in the
top bar. The drawer shows each AI and command box at work, the commands and what they print.

- Command boxes: line by line, as they print.
- Claude Code and Codex: each command as it starts, and its output when the command ends. Their
  programs do not report it earlier.
- Antigravity: the commands, without their output.
- Gemini CLI and AIs behind an address: that they are at work, no commands.

It is kept in memory only: 500 lines a run and the last 12 finished runs. Secrets are masked before
a line is kept, and a private key is left out. Turning the switch off forgets it all.

Code: `src-tauri/src/live_runs.rs`, `src-tauri/src/freeze.rs`, `src/features/terminal-watch/`,
`src/features/freeze/`. Demo: `?terminal=1`, `?freeze=1`.
