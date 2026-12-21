# Verifying a change

The order of checks after a change, what to read from a failure, what never counts as a fix, and when to stop trying.
Keywords: verify, verification, check, gate, test, tests, lint, typecheck, failing, fails, failed, retry, fix the build, ci, red, green, error

## Checklist

- After every change run the gates cheapest first, and stop at the first that fails: types, then lint, then the tests for the files you changed, then the UI check.
- Read only the first error: its file, its line, its message. Fix that one thing, then run the same gate again.
- Never make a gate pass by silencing it: no `@ts-ignore`, `# type: ignore`, `eslint-disable`, `#[allow]`, empty `catch`, deleted assertion or skipped test.
- Never change a test so that it passes, unless the test itself is what the request is about.
- The same gate may fail three times. After the third, stop: write one line starting `BEYOND:` with the command and its first error.
- A change is done when the gate that covers it prints success, and you have quoted that line.

## Rules

### The gates, in order

| # | Gate | Examples | Run it when |
|---|---|---|---|
| 1 | Syntax and types | `tsc --noEmit`, `mypy`, `cargo check`, `go vet` | After every change |
| 2 | Lint and security | ESLint, Ruff, Clippy, Semgrep, Bandit, Gitleaks | Gate 1 passes |
| 3 | Targeted tests | Only the tests for the files you changed | Gate 2 passes |
| 4 | UI check | Open the page headless (`page-check` in the toolbox); check the element, its role and its name | A frontend file changed |

- **Do:** use the project's own commands. The toolbox tool `project-check` finds them; `cheat-check` scans your change for silenced gates.
- **Don't:** run the whole test suite to check one function; run the test that covers it.
- **Why:** a cheap gate that fails in two seconds saves a five-minute run that would fail for the same reason.

### Evidence only

- **Do:** carry forward from a failure exactly: the command, the first failing file and line, the message, at most ten lines of trace.
- **Don't:** paste the whole output back; guess at a cause the output does not show; fix a second error before the first is gone.
- **Why:** later errors are often caused by the first one.

### What is not a fix

| Never | Why it is not a fix |
|---|---|
| `// @ts-ignore`, `// @ts-expect-error`, `as any` | The type error is still there |
| `# type: ignore`, `# noqa` | The same, in Python |
| `// eslint-disable`, `#[allow(...)]`, `//nolint` | The lint rule still applies to the code |
| `catch {}`, `except: pass` | The failure now happens silently |
| Deleting or weakening an `assert` or `expect` | The behaviour is no longer checked |
| `.skip`, `xit`, `#[ignore]`, `@pytest.mark.skip`, `t.Skip()` | The test no longer runs |
| Raising a timeout, a retry count or a tolerance to get green | The fault is hidden, not removed |

- **Do:** when one of these is truly right (a false positive), put the reason in a comment on the same line and say so in your report.

### When to stop

- **Do:** count failures of the same command for the same request. Consilium counts them too.
- **Do:** after the second failure, read the error again from the top before changing anything.
- **Do:** after the third, stop and hand over: `BEYOND: cargo test pager fails 3 times: assertion left 4, right 5 at src/pager.rs:88`.
- **Don't:** try a fourth variation; undo your earlier attempts unless they are wrong.
- **Why:** a small model that has failed three times the same way rarely succeeds the fourth; a larger one usually sees it at once.

### What "done" means

- **Do:** quote the line that shows success (`test result: ok. 12 passed`), name the files changed, and stop.
- **Don't:** say "this should work". Either the gate passed or it has not been run.

### In Consilium

- With Auto-run on, when a local AI says its work is done the app runs the project's checks itself: `cheat-check`, then types, lint and tests as it finds them, or the lines of `.consilium/checks.txt` when the project has that file.
- A failure comes back once with only the failing lines. `TASK: done` is held back until the checks pass.
- The third failure of the same check hands the request to a cloud AI. `npm test` and `npm run test` count as the same check.
- The human can switch this off in Settings ("Check a local AI's work before it counts as done").
