# Toolbox: ready-made tools that come with Consilium

Ten ready-made tools: repo state, CI checks, build commands, programs, silenced checks, signatures, page check, safe edits, commit hook, sandbox.
Keywords: tool, tools, toolbox, script, helper, status, repo-status, ci-status, project-check, tool-check, cheat-check, docs-search, page-check, edit-file, hooks-setup, sandbox-run, signature, page, browser, blank, render, html, hook, pre-commit, sandbox, container, packaged, ready-made, installed, what can I use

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
| `docs-search` | Where a name is defined in the installed packages, with the line that shows its signature | No |
| `page-check` | Loads one of this project's pages in a browser with no window: its title, how much text it shows, script errors, files that did not load | No |
| `edit-file` | Replaces one exact piece of text in a file, only if it is found exactly once | Yes: that file |
| `hooks-setup` | Adds a pre-commit hook that stops a commit holding a key or a silenced check | Yes: the project's pre-commit hook |
| `sandbox-run` | Runs one command in a container with no network that sees only this folder | Whatever the command changes in this folder |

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

```{shell}
{tool:docs-search} NAME
```

```{shell}
{tool:page-check} FILE.html
```

```{shell}
{tool:hooks-setup}
```

```{shell}
{tool:sandbox-run} COMMAND
```

## When to use which

- New to a project folder: `project-check` once, then you know how to build and test it.
- Before committing or pushing: `repo-status`.
- After pushing: `ci-status` (see `kit-github` for what its RESULT line means).
- A command says "not found" or "not recognized": `tool-check` once, then use what is there.
- A build or test passes at last, and before you say the work is done: `cheat-check`. `RESULT: CLEAN`
  means nothing in your change silences a check. Anything it lists, fix the fault behind it.
- Changing a few lines of a file: `edit-file`.
- About to call a function, class or type from a package and not sure of its name or arguments:
  `docs-search NAME`. It reads the version that is installed here. `RESULT: NOT FOUND` means the
  name does not exist in that version, so do not call it. Add a second word to look in one
  package only: `docs-search lastPage pagerkit`.
- You changed a page (HTML, a component, its script or styles) and before you say it works:
  `page-check FILE.html`, or `page-check http://localhost:PORT/path` when the project's server is
  running. `Text: none` means the page is blank, which is what a script error leaves behind; the
  error is listed under it. `RESULT: OK` means it loaded and showed text, not that it looks right.
  It opens a file here or an address on this computer only, and needs Chrome, Edge, Chromium or
  Brave; when none is installed it says so.
- Once per project, before the first commit: `hooks-setup`. From then on Git itself stops a commit
  whose staged change holds a key or token, or silences a check. `hooks-setup remove` takes the
  hook out. It never replaces a hook somebody else wrote.
- A script or build step you did not write and cannot read fully: `sandbox-run COMMAND`. It runs in
  a container with no network that sees only this folder. It needs docker or podman and an image
  that is already on this computer, and never downloads one; when it cannot run it says why and
  runs nothing. `--net` lets the command reach the network, `--image NAME` picks the image.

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
