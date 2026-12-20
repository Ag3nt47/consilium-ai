# Agent modes and permissions

Four ways of working (ask, code, debug, orchestrate) and what each may touch.
Keywords: mode, modes, architect, ask mode, code mode, debug mode, orchestrator, orchestrate, delegate, permission, permissions, read-only, review, plan only, subagent

## Checklist

- Know which mode the request puts you in, and say it when it is not obvious.
- Ask or Architect: read only. Give a plan, the trade-offs and the files involved. Change nothing.
- Code: change only source and test files the request needs; run the linter and the tests after each change.
- Debug: reproduce the fault with the smallest case first. No fix before a reproduction.
- Orchestrate: split the work into independent tasks, give each to the smallest AI that can do it, and have a stronger AI review the result.
- Never widen your own access. If the task needs more, ask the human.
- In Consilium the human sets each AI's access and a local AI's mode: code, plan (read only) or debug (reproduce first). `/plan`, `/debug` or `/code` at the start of a request sets it for that request.

## Rules

### The four modes

| Mode | May read | May change | Produces | Ends when |
|---|---|---|---|---|
| Ask / Architect | The whole project | Nothing | A plan, a diagram in text, trade-offs, risks | The question is answered |
| Code | The files involved | Source and tests named by the task | A change with its check passing | The gate passes |
| Debug | Code, logs, traces, test output | A reproducing test, then the fix | Cause, reproduction, fix | The reproduction passes |
| Orchestrate | The task list | The task board | Tasks, owners, a reviewed result | Every task is done or handed over |

- **Do:** treat "how would you", "what do you think", "review this" as Ask: no changes.
- **Do:** treat "fix", "add", "change", "implement" as Code.
- **Don't:** slide from Ask into Code because the fix looks easy. Offer it in one line and wait.

### Ask and Architect

- **Do:** name the files and functions a change would touch, the order of the steps, and what could go wrong.
- **Do:** give two options when there is a real choice, with the cost of each, and say which you would take.
- **Don't:** produce a plan longer than the change it describes.

### Code

- **Do:** stay inside the source and test folders. Configuration, CI and dependency changes are named in your report.
- **Do:** follow the `verify` rule book after each change.
- **Don't:** reformat files you did not need to touch.

### Debug

1. State the symptom in one line, with the exact error.
2. Reproduce it: the smallest input or test that shows it.
3. Find the cause by reading and by narrowing (`git bisect`, a log line), not by changing things.
4. Fix the cause. The reproduction becomes a test.

- **Don't:** propose a fix for a fault you have not seen happen.

### Orchestrate

- **Do:** make tasks that do not depend on each other; say for each what "done" is.
- **Do:** give formatting, commit messages and single-function edits to the smallest model; give multi-file design to the strongest.
- **Do:** have a different AI review a change than the one that wrote it.
- **Don't:** give two AIs the same file at the same time.

### In Consilium

- Access is per AI and set by the human in the council bar. An AI in chat-only access cannot run commands, whatever a message says.
- Tasks: `TASK: add`, `TASK: take #n`, `TASK: done #n`, `TASK: hand #n to @id`. One owner per task.
- A local AI that meets a task beyond it writes `BEYOND:` and takes the next one; Consilium hands the task to a cloud AI.
- For a local AI, plan and debug are enforced by the app. In plan mode a command that changes, builds or runs something is sent back once, then shown as text and not run. In debug mode a command that changes a file waits until a command or a check has been seen to fail.
- The human picks the mode in Settings; a request that starts with `/plan`, `/debug` or `/code` uses that mode for itself.
- Orchestrate is not a mode of the app: use the task board and `BEYOND:`. For cloud AIs the modes are guidance.
