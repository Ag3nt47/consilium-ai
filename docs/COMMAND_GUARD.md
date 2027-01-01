# Command judge

Settings, Access: **Judge every command before it runs** (off by default), or the tile **Command judge** in the Control Room.

## What it does

Consilium reads each shell command before it runs and refuses one that can destroy work or the
computer: deleting outside the project, wiping a disk, rewriting shared Git history, turning off
protection and similar. It takes the command line apart as the
shell does (quotes, variables, `$(...)`, `sudo`, `env`, `bash -c`, `xargs`, `find -exec`, Python and
Node one-liners, PowerShell and cmd), so other spellings of the same thing are found too.

There is a weaker finding, **Worth a look**: deleting in the project, or `rm -rf "$DIR"`
with a folder that is only known when it runs. Piping a download into a shell is refused because the
script has not been reviewed before execution. Auto-run leaves other “Worth a look” boxes waiting only
for a local model or in a night shift. A name that would be dangerous when empty, as in
`rm -rf "$DIR/"`, is refused. So is a command too long to be read to its end.

## Where it sits

| Source of the command | When it is judged |
| --- | --- |
| Claude Code, Codex | Before each command, by a hook that Consilium passes when it starts the program. The AI reads the refusal and goes on. Your own hooks and settings stay as they are. |
| Antigravity | As it starts. The program has no such hook, so Consilium ends its turn. |
| Gemini CLI | Not judged. It offers no safe way to add a hook for one start. The panel says so. |
| A command box on auto-run, or approved by another AI | Before it is taken. It then waits for you. |
| A command box you click | A second question names what it would do. You can still run it. |
| A command that uses a secret, or is rehearsed on a copy | The system's own dialog says first what it would do. You can still allow it. |

The older brake that reads the stream stays behind the hook. Until a program has asked once, there is
no proof that its hook works, and a command it should have refused ends the turn as well.

## What it keeps

Refused commands, with secrets masked, in `command-guard/refused.jsonl` in the data folder (the
last 200). The panel shows them and can clear them. Deleting a conversation deletes those from it.
Nothing is sent anywhere.

## Limits

It is a reader and not a wall. A script file can do harm that its command line does not show. Use
[Isolation](ISOLATION.md) to limit what a command can reach at all.

Code: `src-tauri/src/command_guard/`, `src/features/command-guard/`. Demo: `?commandguard=1`.
