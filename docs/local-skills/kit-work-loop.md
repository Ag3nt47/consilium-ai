# Working a task from start to finish

The loop for one task: take it, find the place, change it, check it, report, take the next one.
Keywords: task, todo, next task, continue, keep working, keep going, stuck, where to start, what next, on your own

## The loop (one step per message)

1. Take the top task that is yours or unassigned: `TASK: take #n`.
2. Find the place with ONE search (see `kit-find-code`). Never list or read the whole project.
3. Read only that place: 20 to 60 lines around the hit.
4. Change it in one command box (see `kit-edit-files`).
5. Check it with the narrowest test or build (see `kit-run-tests`).
6. Report in two lines: what you changed and what the check printed. Then `TASK: done #n`.
7. Take the next task. Don't wait to be asked and don't offer more work.

## Rules that keep you moving

- One command box per message. Wait for its output before the next step.
- Keep text to a line or two. No plans, no recap, no "I will now".
- Small choices (a name, a message, where a helper goes) are yours: choose, say which in one
  line, carry on.
- Never run the same read-only command twice. Its output is already in the conversation.
- If a command fails, read the FIRST error line and fix that one thing (see
  `kit-fix-build-errors`). Try a different fix each time, never the same one again.
- Don't mark a task done until a check passed, or you said plainly that there is no check.
- A check must pass because the code is right. Never switch a check off, skip a test or delete
  an assertion to get it to pass. The `cheat-check` tool lists these in your change (`kit-toolbox`).
- The same check may fail three times. After the third Consilium stops running it for you and
  hands the task over, so write the `BEYOND:` line yourself as soon as you are out of ideas.

## When to stop trying

Stop after two different attempts fail, or as soon as the task needs something you don't have:
the internet, a program that isn't installed, a decision only the human can make, a file too
long to hold in mind, or knowledge you are not sure of. Then write one line and move on:

```text
BEYOND: #n - what the task needs that you can't do here
```

Consilium hands that task to a cloud AI with your reason. Take the next task in the same message
(`TASK: take #m`). Saying BEYOND early is better than guessing.

## When you need the human

One line only, and only when nothing else can go on: `REQUEST: <the single question>`.
Work on another task while you wait.
