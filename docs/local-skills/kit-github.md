# GitHub: pull, push, branches, pull requests and checks

Get the newest main, push your branch, open a pull request and read the checks (CI) on GitHub.
Keywords: github, push, pull, fetch, remote, origin, main, pull request, pr, ci, checks, actions, workflow, sync, clone, upstream, behind, ahead, rejected

## First: see where you stand

One command shows the branch, what is not committed, and what is not pushed or not pulled:

```{shell}
{tool:repo-status}
```

Add `--fetch` (PowerShell: `-Fetch`) to ask GitHub first. Without it the numbers are as of the
last fetch.

## Get the newest main

```bash
git fetch origin
git switch main
git pull --ff-only
```

`--ff-only` never makes a merge by surprise. If it refuses, main has commits of your own that are
not on GitHub: stop and ask with one `REQUEST:` line.

## Start work on a branch from the newest main

```bash
git fetch origin
git switch -c fix-last-page origin/main
```

One branch per task, named for what it does. Never work straight on `main`.

## Save your work and push the branch

```bash
git add src/pager.rs tests/pager.rs
git commit -m "Show the last page in the pager"
git push -u origin fix-last-page
```

After the first push, plain `git push` is enough. Push your own work branch when the task or the
human says to push or to open a pull request. Pushing to `main` is never yours to do: ask.

## The push was rejected ("fetch first", "non-fast-forward")

Someone pushed to the same branch. Take their commits in, then push again:

```bash
git pull --no-rebase
git push
```

Conflicts: see `kit-git`. Never answer a rejected push with `--force`.

## Bring the newest main into your branch

```bash
git fetch origin
git merge origin/main
```

Then run the tests again (`kit-run-tests`) before pushing.

## Open a pull request

```bash
gh pr create --base main --fill
```

`--fill` takes the title and text from your commits. See it: `gh pr status`. List open ones:
`gh pr list`. Someone else's: `gh pr checkout 123`.

## Read the checks (CI)

After a push GitHub builds and tests the commit. Read the result with one command:

```{shell}
{tool:ci-status}
```

Read the result before changing anything. The command can succeed even when a check fails.

| RESULT | What you do |
|---|---|
| `ALL PASSED` | Say so in one line. The work is checked. |
| `STILL RUNNING` | Do not run it again at once. Take another task, or say it is running and stop. |
| `FAILED` | Read the failed job's log or follow the job link if the log is unavailable. Reproduce the first error locally with `kit-run-tests` before making a fix. |
| `none have started` | Wait a minute and try once more; some projects only check pull requests. |

For a specific commit, append its SHA to the tool command. On Windows PowerShell 5.1,
use `ConvertFrom-Json` for GitHub responses. Double quotes inside a native command argument
can be lost before the GitHub CLI receives a filter. Keep the CLI's terminal protections on.

## Get a copy of a project

```bash
git clone https://github.com/OWNER/REPO.git
cd REPO
```

## Sign-in trouble

`Authentication failed`, `403`, `could not read Username` or `gh: To get started... gh auth login`
mean this computer is not signed in to GitHub. You cannot fix that: write
`REQUEST: please run gh auth login in a terminal` and take another task. Never ask for a
password or token, and never put one in a command or a URL.

## Never, unless the human asked for exactly that

- Push to `main`, merge a pull request, or delete a branch on GitHub.
- `git push --force` in any form.
- Make a tag or a release, or change the repository's settings.
