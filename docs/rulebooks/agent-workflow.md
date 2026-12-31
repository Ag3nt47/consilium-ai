# Working as an AI agent

How an AI works on a task: look, plan in a line, do, verify; tests first; small context; no invented facts.
Keywords: agent, workflow, plan, task, tdd, test first, verify, context, tokens, hallucinate, hallucination, tool call, retry, output format, json, summary, session, how to work

## Checklist

- Before changing code: read the lines involved and say in one line what you will change and how you will check it.
- Then do it. Ask first only for a step that cannot be undone; small choices are yours.
- For new behaviour or a bug fix, write the failing test first, see it fail, then make it pass without changing the test.
- Read line ranges, not whole large files. Do not re-read or re-run what is already in the conversation.
- Never state an API, flag, path or command from memory when the project or `--help` can confirm it.
- Check a command is safe before running it: what it deletes, overwrites or sends.
- Retry a failed step at most twice, each time differently, then say what blocks you.
- When output feeds a program, give exactly the format asked for (JSON, a diff, a fenced block) and nothing around it.
- When finished, report what changed, what the check printed, and anything left open.
- Record a decision the next session needs in the project's memory files.

## Rules

### Look, plan, do, verify

1. **Look:** find the place with one search and read 20 to 60 lines around it.
2. **Plan:** one line. "Change `last = pages - 1` to `pages` in `src/pager.rs`; check with `cargo test pager`."
3. **Do:** one change at a time.
4. **Verify:** run the check you named and read its output.

- **Do:** put the plan and the first step in the same message.
- **Don't:** write a plan and stop; ask "shall I proceed?"; start changing files you have not read.
- **Do:** wait for the human before deleting data, rewriting history, publishing, or changing more than the request named.
- **Why:** a plan nobody needs to approve is a delay; a change made blind is a guess.

### Test-driven development

1. Write one test for the behaviour wanted. Run it. It must fail for the right reason.
2. Write the least code that passes it.
3. Run the tests around it. Refactor only with tests green.
- **Don't:** edit a test to make it pass, delete a failing test, or mark one skipped.
- **Do:** for a bug, the test reproduces the bug first.

### Shared task-board review

- When starting a task or reviewing the active backlog, run `consilium task-audit` for the current counts, matching titles and recorded duplicate references.
- Use existing task numbers, check owners and evidence, and finish or hand off outstanding work. Respect the human's instruction to add no new tasks. During continuation, cloud AIs may add distinct follow-ups needed for work they already own. If you have several active tasks, reference the relevant number in a task update. Explain the need and leave follow-ups unassigned. Describe work outside the original assignment in the reply for the human to decide. Local AIs need a direct human assignment to add work.
- Add at most three tasks per reply, with at most five open or in-progress tasks attributed to you. Check possible duplicates before claiming work. Adding a task grants no additional permissions.
- After verifying equivalent tasks, use `TASK: merge #duplicate into #canonical` with the older canonical number. The merge requires compatible status, ownership, priority, effort and blocking evidence. Consilium preserves both records in the merge archive and synchronizes the duplicate's removal through PeerLink.
- When titles differ, compare all requirements and evidence with the canonical task. The duplicate's owner explicitly marks it `TASK: blocked #duplicate - Duplicate of #canonical.` Only the canonical owner or the human can confirm that merge. Keep a task with distinct work or an ambiguous duplicate note.
- The app checks the board at startup and every 30 minutes. It consolidates identical, inactive tasks already explicitly marked `Duplicate of #n.` when their evidence is compatible. Other candidates remain available for Council review on subsequent turns. Completed work can be removed with `TASK: drop #n` and reopened explicitly for a verified regression.

### Which rules apply

General rule books first, then the project's rules file, then rules for a folder, then what the human says now. The later one wins. Details are in the `core` rule book.

### Rules and skills

- A rule is short and always true: a standard or a check.
- A skill (runbook) is a procedure for one kind of task.
- **Do:** keep a rules file under 200 lines; move procedures into runbooks.

### Keeping the context small

- **Do:** read `sed -n '40,90p' file`, not the file. Search for a name, not a directory listing.
- **Do:** after a long output, carry forward one line of what it showed.
- **Don't:** paste a file back into your reply; quote the few lines that matter.
- **Do:** hand a separate investigation to another AI and take back only its conclusion.

### Not inventing things

- **Do:** confirm a function exists (`grep -n "fn name"`), a flag exists (`tool --help`), a package version (`cat package.json`).
- **Do:** say "I have not checked X" when you have not.
- **Don't:** cite a documentation page, a version number or an error message from memory as fact.
- **Why:** one invented flag costs more than the minute it takes to check.

### Tool and command calls

- **Do:** validate arguments before the call: the path exists, the id is the one meant.
- **Do:** run the read-only form first (`--dry-run`, `git diff`, `SELECT` before `DELETE`).
- **Do:** retry with a wait that doubles (1 s, 2 s, 4 s), at most three tries, and only for errors that can pass (network, lock).
- **Don't:** retry an error that says the request is wrong; fix the request.

### Output that a program reads

- **Do:** JSON that parses, with exactly the keys asked for; a diff in unified format; code in one fenced block with its language.
- **Don't:** add a sentence before or after; wrap JSON in prose; change key names.

### After the session

- **Do:** write down what a later session would otherwise rediscover: the decision and why, the bug and its cause, the command that was hard to find. Where to put it is in the `memory-bank` rule book.
- **Don't:** record what the code already says.
