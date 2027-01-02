# Self-maintenance

Three switches under Settings → Council, all off at first. Control Room → **Upkeep when idle** shows what they do (`?upkeep=1` in the browser demo).

| Switch | What it does |
|---|---|
| Start the night shift when the council is idle | Starts the [night shift](NIGHT_SHIFT.md) as you set it up when nobody has written and no AI, command or update is at work. It rests after each shift, longer after one that got nothing done, and the shifts it begins in one day share the tokens you allow one night. When you write, or an update stands ready, it finishes the job it is on and begins no other. Stop all ends it at once. |
| Keep work in copies out of each other's files | A file belongs to the first copy of the project that changed it, for as long as it stays changed there. AIs in the other copies are told; a night-shift job that holds a file of another does not count as finished. Nothing is locked on the disk. |
| Hand faults straight back to the AI that made them | If one AI answered, it gets the new faults with line numbers. If several answered, Consilium sends only faults in verified edits to their authors. You see any remaining faults. A request can start at most two repair rounds. |

## How a repair gets back to its author

When several AIs answer a request, Consilium checks each file separately. With this switch on, a successful local `EDIT` command leaves a receipt alongside the conversation's files. The receipt holds hashes of the path and the text before and after the edit. Consilium checks that one AI made every recorded edit from the last committed version to the text it checked. It verifies the current file again before asking for a repair.

If you edited the command before running it, two AIs changed the same file, or the change came from a linked computer, a shell script or a provider's own tools, the check may have no verified author. You see those faults without starting a repair round for them. A read-only or switched-off AI never receives a repair request.

## A job goes on, whoever does it

Each night-shift job has a small checkpoint in the data folder: where it began, the commit it is at, the files it changed, what is not committed, the checks that ran with their results, and what is left. Consilium reads all of it from Git and the commands that ran; none of it is an AI's word. Whoever takes the job over is given it: a local AI when the cloud allowance is used up, the cloud AI when it is back, or either after a restart.

Two linked computers that took the same entry of a list notice it, and the one that began later leaves it. If it has changed files by the time it notices, its copy is kept. Entries are compared by their titles, so two projects with an entry of the same name are taken for one.

## Files that are left out

Lock files, minified files and whatever Git marks as `linguist-generated` are named in the Git status the AIs get, but their contents are not. A project adds its own in `.consilium/ignore`, one pattern a line, like `.gitignore`. `!Cargo.lock` takes a usual one back in.

In `.gitattributes`, both `linguist-generated` and `linguist-generated=true` exclude files from patch excerpts, Git project indexing, dependency maps and automatic CLI preflight. These files do not count toward the 16-source limit. Use `linguist-generated=false` to override a broader generated pattern or pass a file name to preflight to check it directly.

## Syntax of more languages

The check of changed files also asks `bash -n`, `gofmt`, `php -l` and `ruby -c`, for files of those kinds, when the program is installed. None of them runs the file. On macOS a script with newer syntax than its bash 3.2 knows is not asked about, and on Windows the bash that only starts Linux is not used.

In Settings → Tools → Offline skills → Source outline, choose an updated JavaScript or TypeScript file and build again. A same-name selection compares the entire text. The worker reuses unchanged syntax where possible, reads a fresh tree for a complete replacement and clears invalid input. Nothing is sent to a provider.

On the command line:

```
node scripts/symbol-map.mjs <file> --filter <name>     declarations and their lines, in 17 languages
node scripts/symbol-edit.mjs <file> <name>             prints one declaration and its mark
node scripts/symbol-edit.mjs <file> <name> --mark <mark> --with <file>
node scripts/local-preflight.mjs --changed             changed sources since HEAD
node scripts/local-preflight.mjs --json --since <full-commit>
```

`symbol-edit` changes the file only when the declaration is still the one that was read and the result parses.

### Check an entire task in a Git worktree

Record `git rev-parse HEAD` when work starts. Pass that full commit ID to `--since` from the same worktree to check the final source changes, including edits already committed by the AI and new files Git would track. A change reverted before the check drops out. The report names the base and current commits, so a reviewer can tell which history was checked. Missing or unrelated commits, unresolved merges and a change of HEAD during the check stop the report with exit code 2.

Both `--changed` and `--since` stop with exit code 2 while Git lists unresolved conflicts, even if the visible conflict markers are gone. Use `git status` to find the affected files. To check other work independently, pass up to 16 file names. Explicit checks stop on conflicts in those files only. For a deletion, name the tracked file itself. A deleted folder cannot stand in for its contents.

Both automatic modes use the same 16-source limit and exclude generated files. If a selected changed source is a symbolic link, preflight stops with exit code 2 rather than following it or reporting a clean, incomplete scope. Inspect the link with Git and check ordinary source files explicitly; explicit checks still refuse targets outside the current worktree. The check reads the current files, including unstaged edits. Pause edits while checking because the files are not locked. A passing check covers whitespace and supported syntax only. The Git fixtures in `scripts/local-preflight.test.mjs` and `tests/local-preflight.test.mjs` check committed and pending edits, unresolved conflicts and literal file names without modifying the index during preflight.

## How AIs hand work over

Control Room → **Hand-off check** (`?handoffs=1`) asks one AI four fixed, made-up questions with the rules every real turn has, and counts what needs no opinion: whether the receiver could read the checkpoint, whether it went to the right AI, whether it says what failed, and how long it is. You approve each round.

## Clearing up

Control Room → **Clear up after finished work** (`?clearup=1`) lists copies and `consilium/` branches that no job needs. A copy can go only when every commit in it is on a branch of the project and nothing in it is uncommitted. Ignored files keep a copy unless they are in a known build or test folder. Inside those folders Consilium looks for private files, databases and nested repositories. It leaves the copy alone if inspection fails or reaches its limit of 60,000 entries or two seconds per generated folder. Extra settings in the job's Cargo folder also stop cleanup. A branch can go only when all its commits are in the current one. The rest is shown with the reason it stays. The selection shows an estimated size. **Look again** clears it. The approval binds each name to the project and commit you reviewed. A changed revision requires a fresh selection.

## What the engine spends its time on

Control Room → **The app's own steps** (`?steptimes=1`) counts how long each kind of request waits and runs. Only names from the program, counts and milliseconds are kept. While it is on, the night shift gives the slowest ones to a job that looks for an improvement in Consilium itself.

## Not shown to work here

None of this has run for a whole night with real AIs, on two linked computers, or in an installed app on macOS or Windows. The tests use made-up AIs and real Git projects.
