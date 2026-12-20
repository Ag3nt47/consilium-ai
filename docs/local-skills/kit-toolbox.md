# Toolbox: ready-made tools that come with Consilium

Six ready-made tools: repo state, CI checks, build commands, programs, silenced checks, safe edits.
Keywords: tool, tools, toolbox, script, helper, status, repo-status, ci-status, project-check, tool-check, cheat-check, edit-file, packaged, ready-made, installed, what can I use

Each tool is one command. Use it instead of working the same thing out with several commands.
In this library the commands below are already filled in for your computer: copy them as they
are.

## The tools

| Tool | What it prints | Changes anything? |
|---|---|---|
| `repo-status` | Branch, remote, commits not pushed or not pulled, files not committed, last 5 commits | No |
| `ci-status` | GitHub's checks for your commit, and the end of the log of a failed one | No |
| `project-check` | What kind of project this is and its build and test commands | No |
| `tool-check` | Which developer programs are installed, with versions | No |
| `cheat-check` | Lines in your change that silence a check: an ignored type error, a skipped test, an empty catch | No |
| `edit-file` | Replaces one exact piece of text in a file, only if it is found exactly once | Yes: that file |

```{shell}
{tool:repo-status}
```

```{shell}
{tool:ci-status}
```

```{shell}
{tool:project-check}
```

```{shell}
{tool:tool-check}
```

```{shell}
{tool:cheat-check}
```

## When to use which

- New to a project folder: `project-check` once, then you know how to build and test it.
- Before committing or pushing: `repo-status`.
- After pushing: `ci-status` (see `kit-github` for what its RESULT line means).
- A command says "not found" or "not recognized": `tool-check` once, then use what is there.
- A build or test passes at last, and before you say the work is done: `cheat-check`. `RESULT: CLEAN`
  means nothing in your change silences a check. Anything it lists, fix the fault behind it.
- Changing a few lines of a file: `edit-file`.

## edit-file

Put the text to find first, copied exactly from the file with its spaces, then the middle line
`---- replace with ----`, then the new text. Nothing after the middle line deletes the text.

On Linux and macOS:

```bash
bash "{tools}/edit-file.sh" src/pager.rs <<'EDIT'
    let last = pages - 1;
---- replace with ----
    let last = pages;
EDIT
```

On Windows (the closing `'@` must start its line):

```powershell
@'
    let last = pages - 1;
---- replace with ----
    let last = pages;
'@ | & "{tools}\edit-file.ps1" src\pager.rs
```

What it answers:

- `Changed FILE at line N`: done. Look at it with `git diff -- FILE`.
- `Not found`: the text differs from the file, often by spaces. It shows where the first line
  is; read those lines again and copy them exactly.
- `Found 2 times`: add one more line before or after to the text to find, so it is found once.

## Lines Consilium itself acts on

These are not commands. Write them on a line of their own in your message, outside a command box:

| Line | What Consilium does |
|---|---|
| `TASK: take #4` | Makes task 4 yours and in progress |
| `TASK: done #4` | Marks it done |
| `TASK: add Write a test for the empty list` | Adds a task to the shared list |
| `TASK: blocked #4 - waiting for the API key` | Marks it blocked with the reason |
| `BEYOND: #4 - needs the internet` | Hands the task to a cloud AI with your reason |
| `REQUEST: Which port should the server use?` | Asks the human one question |

See `kit-work-loop` for the order to use them in.
