# Skill vault and tool wrappers

Two switches, both off at first: **Skill vault** and **Tool wrappers** (Settings, Tools).

## Skill vault

A skill is a Markdown text of at most 16 KB that says when to use it and how. It gets in in one of these ways:

- You write it or import a Markdown file in the window.
- **Follow a GitHub skill** previews a public Markdown file at a specific branch and path. **Save
  and follow updates** keeps the previewed text. With GitHub content updates enabled in Settings →
  Updates, Consilium checks on startup and every 30 minutes, and saves changed text as a new
  version. Editing the text or choosing an older version pauses following. Select the last
  GitHub version again to resume. Retiring the skill also pauses it.
- An AI proposes one in its reply, in a `vault-skill` fence. A card names it and its checksum. It is kept only after you approve, and only while the message with that text stands in the chat.
- You save a tool wrapper, which describes itself.

Each skill keeps its last ten versions, and you can go back to one. A text that looks like it holds a password or a key is refused. A text that was changed outside Consilium no longer has its checksum and is given to no AI until it is saved again.

The AIs are told the names in the vault and are given the one skill that fits the request. A retired skill is given to nobody.

`skill-vault/INDEX.md` and `index.json` in the data folder list names, summaries, versions, licences and SHA-256 checksums, without the texts. They are made to be shared, but nothing sends them anywhere.

### Handing skills to an AI

Under **Hand over** you choose skills from the vault, the tool notes that come with Consilium and your own runbooks, and one AI of the council. You see the exact text. A card in the chat names the AI, the length and the checksum. After your yes that text is sent once. If a skill changed in between, nothing is sent.

## Tool wrappers

A wrapper is a small script (`.sh` and `.ps1`) that starts one tool and passes on only the options and commands you ticked. Anything else ends it before the tool starts. If you chose commands, the command has to be the first word. If the tool has commands and you chose none, the wrapper passes on options only. Removing a wrapper retires its skill. The `.sh` script is tested by running it. The `.ps1` script has not been run yet, only its text is tested.

- **A program on this computer.** Its help is read by running it with `--help` and `--version` in an empty folder, at most ten seconds each. A card asks first and names the exact file and its checksum. Shells, interpreters and the like are not wrapped, because they run anything they are given.
- **A tool of a project you took apart** with `/deconstruct`. Its options are read from its source (commander, yargs, argparse, click, Go's flag, clap). Nothing of it is run. Only JavaScript and Python tools can be started from their source; build others first and wrap them by name.

Limits: help texts differ, so an option its author left out is missing here too, and the options that belong to one subcommand only are not looked up. A value can still name any file. The wrapper holds back mistakes and is no sandbox, and every run still waits for your approval like any command. Write short options one by one.
