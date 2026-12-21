# Debugging: find out why code does the wrong thing

Reproduce the fault with one command, narrow it to one place, prove the cause, then fix only that.
Keywords: debug, bug, wrong, broken, crash, crashes, exception, traceback, panic, stack trace, not working, fails, unexpected, why, investigate, reproduce, regression

## 1. Reproduce it with one command

Until one command shows the fault, you are guessing. Use the narrowest one:

```bash
cargo test last_page_is_shown 2>&1 | tail -30
```

No test shows it? Run the program with the input that goes wrong, or write a three-line test
first (`kit-run-tests`). Keep that command: it is also how you prove the fix.

## 2. Read the message, all of it, once

| It says | Read |
|---|---|
| Python `Traceback` | The LAST lines: the error type and message, then the lowest frame in YOUR files |
| Rust `panicked at src/x.rs:44:9` | That file and line; the message after it says what was violated |
| JavaScript `TypeError ... at fn (file.js:10:5)` | The first `at` line that is in your project, not in `node_modules` |
| `assertion failed: left == right` | The two values: which one is wrong, and where it was computed |
| Exit code only, no message | Run again with more output: `-v`, `--verbose`, `RUST_BACKTRACE=1` |

Then read 20 to 40 lines around that place (`kit-find-code`). Not the whole file.

## 3. Find out, don't assume

Print the values just before the line that fails, run the one command again, then remove the print.

| Language | Print |
|---|---|
| Rust | `eprintln!("pages={pages} last={last}");` or `dbg!(&value);` |
| Python | `print(f"{pages=} {last=}", flush=True)` |
| JavaScript, TypeScript | `console.error("pages", pages, "last", last);` |
| Go | `fmt.Fprintf(os.Stderr, "pages=%v last=%v\n", pages, last)` |
| Shell | `set -x` at the top of the script |

## 4. Did it ever work?

```bash
git log --oneline -5 -- src/pager.rs
git diff HEAD~1 -- src/pager.rs
```

To see whether YOUR uncommitted change causes it, put the change aside, run the command, and
take the change back:

```bash
git stash
cargo test last_page_is_shown 2>&1 | tail -5
git stash pop
```

## 5. Fix the cause, in one place

- Change the line that is wrong, not the test that caught it.
- Never hide a fault: no empty `catch`, no `unwrap_or_default()` over a real error, no skipped test.
- Run the command from step 1. It must pass now, and the tests around it too.
- Report in two lines: the cause, and the line you changed.

## Common causes worth checking first

- Off by one: `<` against `<=`, `len` against `len - 1`, an index that starts at 0 or at 1.
- An empty list, an empty string, zero, or a missing value that the code did not expect.
- A stale build: build again before believing a result (`kit-fix-build-errors`).
- Two things with the same name: you are reading one and the program runs the other.
- Text that only looks the same: a trailing space, a different line end, upper against lower case.

## When to stop

Two different fixes failed, or the fault only shows on another computer, under load, or after a
long time: write `BEYOND: #n - what you found so far` with the command that reproduces it. That
command is the most useful thing you can hand over.
