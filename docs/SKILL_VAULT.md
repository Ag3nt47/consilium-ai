# Skill vault and tool wrappers

Two switches, both off at first: **Skill vault** and **Tool wrappers** (Settings, Tools).

## Skill vault

A skill is a Markdown text of at most 16 KB that says when to use it and how. It gets in in one of these ways:

- You write it or import a Markdown file in the window.
- An AI proposes one in its reply, in a `vault-skill` fence. A card names it and its checksum. It is kept only after you approve, and only while the message with that text stands in the chat.
- You save a tool wrapper, which describes itself.

Each skill keeps its last ten versions, and you can go back to one. A text that looks like it holds a password or a key is refused. A text that was changed outside Consilium no longer has its checksum and is given to no AI until it is saved again.

The AIs are told the names in the vault and are given the one skill that fits the request. A retired skill is given to nobody.

`skill-vault/INDEX.md` and `index.json` in the data folder list names, summaries, versions, licences and SHA-256 checksums, without the texts. These indexes stay local.

### Public skill index

Open **Settings → Tools → Offline skills → Public skill index**. Search the bundled catalog by name, task or keyword without a connection. Choose a runbook to read its summary and checksum. GitHub links open the current public version, which may differ from this build.

The [published directory](local-skills/README.md) and [JSON catalog](local-skills/index.json) cover only the starter Markdown files listed in `src-tauri/src/skills.rs`. The generator never scans personal runbooks or the vault. Checksums cover the original files with LF line endings, before local tool paths are filled in.

After reviewing a change to a bundled runbook, run `node scripts/public-skills.mjs --write` and review both generated files alongside the change. Run `node scripts/public-skills.mjs --check` to check for drift. The Node test suite runs this check too.

### Choose automatic skills for each AI

With **Skill vault** on, open **Get to know a new AI** and choose **Vault skills and tool instructions** on a council member’s card. Check **Use only the skills I select**, choose the skills, then **Save skill choices**. An empty selection gives that AI no automatic vault instructions. Clear the checkbox and save to restore the default of all active skills, including future additions.

The selection limits both the list of names and the skill that can match a request. It follows the council member across chats and model changes, even if you repeat or forget the onboarding questions. Edits to a chosen skill stay selected. A retired skill is skipped, and deleting and recreating its name requires choosing it again. The app stores choices locally in `skill-vault/assignments.json`, outside the shareable index. If the choices file cannot be read, automatic vault instructions are withheld until it is repaired.

Tool wrappers appear here as instructions. Choosing them grants no file access or permission to run commands. The built-in toolbox, starter runbooks and one-time handovers have separate controls.

### Handing skills to an AI

Under **Hand over** you choose skills from the vault, the tool notes that come with Consilium and your own runbooks, and one AI of the council. You see the exact text. A card in the chat names the AI, the length and the checksum. After your yes that text is sent once. If a skill changed in between, nothing is sent.

### Review an offline batch before exporting

From the checkout, run `node scripts/offline-skills.mjs --review local-preflight runbook:build`. Replace `runbook:build` with a runbook you installed or choose other IDs from `node scripts/offline-skills.mjs`.

Read the local JSON preview. It contains the exact Markdown, the ordered IDs, the character and UTF-8 byte counts and the SHA-256 digest. Keep this output private. Review it for sensitive information yourself. To export the same text, use `node scripts/offline-skills.mjs --export-reviewed DIGEST local-preflight runbook:build`, replacing `DIGEST` with the preview’s 64 hexadecimal digits. The digest covers the final newline too.

The command reads only the chosen files again and prints nothing to standard output if their exported text or order changed. Repeated IDs count once. The reviewed mode refuses malformed UTF-8, empty or NUL-containing runbooks, council request lines and batches above 24,000 characters. Each runbook is limited to 16 KiB. The original `--export` remains available for direct local output without a review check.

The tests in `tests/offline-skills.test.mjs` use a temporary home folder and verify Unicode counts, missing and changed files, and refusals without partial output. The CLI checks the selected regular file's identity, size and modification metadata before opening, on the open file handle and pathname, and after the bounded read. Where the OS provides the no-follow open flag, opening a replacement symbolic link is also refused by the OS. Deterministic filesystem-boundary fixtures replace a selected file with another file or a symbolic link just before opening, or change its bytes during reading. Neither a reviewed batch nor a direct export emits any Markdown on refusal. This is not a sandbox against another local process with write access to the entire library or its parent directories, and the separate native runbook reader and installed desktop require their own trials. Both commands run locally. They never contact an AI, authorize a handoff or run any exported instructions.

## Tool wrappers

A wrapper is a small script (`.sh` and `.ps1`) that starts one tool and passes on only the options and commands you ticked. Anything else ends it before the tool starts. Put the selected command first. If the tool has commands and you chose none, the wrapper passes on options only. Removing a wrapper retires its skill.

For Git, you can also select `-C` and a command such as `status`. That allows one directory before the command, as in `-C "my project" status`. The directory must be nonempty and cannot start with a dash. Re-save an older wrapper to pick up this change. Tests run the generated scripts against a temporary Git repository with the available shells. Both `sh` and PowerShell 7.7 passed on Linux.

- **A program on this computer.** Its help is read by running it with `--help` and `--version` in an empty folder, at most ten seconds each. A card asks first and names the exact file and its checksum. Shells, interpreters and the like are not wrapped, because they run anything they are given.
- **A tool of a project you took apart** with `/deconstruct`. Its options are read from its source (commander, yargs, argparse, click, Go's flag, clap). Nothing of it is run. Only JavaScript and Python tools can be started from their source; build others first and wrap them by name.

Limits: help texts differ, so an option its author left out is missing here too, and the options that belong to one subcommand only are not looked up. A value can still name any file. The wrapper holds back mistakes and is no sandbox, and every run still waits for your approval like any command. Write short options one by one.

### Drafting from pasted help

1. Turn on **Tool wrappers** and open **Draft a wrapper from pasted help**. Paste one program’s plain `--help` output, including its `Usage:` line and an indented commands or options table. Choose **Draft choices**. The draft stays in the open panel. This step runs no program, asks no AI and writes no files.
2. To preview scripts, use a program you trust that has already been inspected. **Ask to read its help** is a separate action. It runs the program only after you approve its exact file in chat. Once inspected, paste the help again if you closed the panel.
3. On the matching program, choose **Preview matching choices**. This requires an unsaved wrapper with all boxes clear. Check the selected aliases, edit the choices if needed and review both shell scripts and the skill before choosing **Save this wrapper**.

The draft recognizes `help`, `version`, `status`, `list` and `info`, and a few flags such as `-h, --help` and `--no-color`. The program name and option aliases must match the inspection exactly. Flags that take a value, including Git’s `-C`, still require a manual choice. The draft discards pasted descriptions. A familiar command name doesn't guarantee what the program will do.
