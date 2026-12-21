# Git: see, save and undo your changes

The few Git commands needed to work on a branch, commit only your files and undo a mistake.
Keywords: git, commit, branch, diff, status, undo, revert, restore, stash, merge, push, pull, history, log

## See where things stand

The `repo-status` tool shows branch, changes and unpushed commits in one go (`kit-toolbox`). By hand:

```bash
git status --short
git diff -- path/to/file
git log --oneline -5
```

## Work on a branch

```bash
git switch -c fix-last-page
```

Already exists: `git switch fix-last-page`. Which branch am I on: `git branch --show-current`.

## Commit only what you changed

Name the files. Never `git add -A` or `git add .` without reading `git status` first: they pick
up logs, build output and secrets.

```bash
git add src/pager.rs tests/pager.rs
git commit -m "Show the last page in the pager"
```

A good message says what the change does, in one line, starting with a verb.

## Undo

| What went wrong | Command |
|---|---|
| A file I edited is wrong, not committed | `git checkout -- path/to/file` |
| I staged a file by mistake | `git restore --staged path/to/file` |
| My last commit message is wrong, not pushed | `git commit --amend -m "Better message"` |
| A commit was a mistake | `git revert <hash>` (makes a new commit that undoes it) |
| Put work aside for a moment | `git stash` and later `git stash pop` |

## Get other people's work

```bash
git pull --rebase
```

If it says CONFLICT: open each named file, find the lines between `<<<<<<<` and `>>>>>>>`, keep
the right version, delete the marker lines, then `git add FILE` and `git rebase --continue`.
More than two conflicted files is a job for a cloud AI: `git rebase --abort`, then write
`BEYOND: #n - merge conflicts in <files>`.

## Never, unless the human asked for exactly that

- `git push --force`, `git reset --hard`, `git clean -fd`, deleting branches: they destroy work.
- Pushing to `main` or publishing: ask first with one `REQUEST:` line. Pushing your own work
  branch, pull requests and checks: see `kit-github`.
- Committing files that hold passwords, keys or tokens.
