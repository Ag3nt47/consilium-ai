# Command judge

Settings, Access: **Judge every command before it runs** (off by default), or the tile **Command judge** in the Control Room.

## What it does

Consilium reads each shell command before it runs and refuses one that can destroy work or the
computer: deleting outside the project, wiping a disk, rewriting shared Git history, piping a
download into a shell, turning off protection and similar. It takes the command line apart as the
shell does (quotes, variables, `$(...)`, `sudo`, `env`, `bash -c`, `xargs`, `find -exec`, Python and
Node one-liners, PowerShell and cmd), so other spellings of the same thing are found too. What it
cannot resolve, such as `rm -rf "$DIR"` with an unknown folder, counts as dangerous.

## Where it sits

| Source of the command | When it is judged |
| --- | --- |
| Claude Code, Codex | Before each command, by a hook that Consilium passes when it starts the program. The AI reads the refusal and goes on. Your own hooks and settings stay as they are. |
| Antigravity | As it starts. The program has no such hook, so Consilium ends its turn. |
| Gemini CLI | Not judged. It offers no safe way to add a hook for one start. The panel says so. |
| A command box on auto-run | Before auto-run takes it. It then waits for you. |
| A command box you click | A second question names what it would do. You can still run it. |

The older brake that reads the stream stays behind the hook.

## What it keeps

Refused commands, with secrets masked, in `command-guard/refused.jsonl` in the data folder (the
last 200). The panel shows them and can clear them. Nothing is sent anywhere.

## Limits

It is a reader and not a wall. A script file can do harm that its command line does not show. Use
[Isolation](ISOLATION.md) to limit what a command can reach at all.

Code: `src-tauri/src/command_guard/`, `src/features/command-guard/`. Demo: `?commandguard=1`.
