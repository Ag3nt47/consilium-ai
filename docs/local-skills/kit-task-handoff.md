Resume a numbered task using the previous owner's checkpoint and current evidence.
Keywords: handoff, checkpoint, resume, reassignment, fallback, exhausted, verification, task

# Check the assignment

1. Match the number in the current request, the board and the handoff.
2. Check that you own the task and that it is reserved for this turn.
3. Follow the newest human instructions. A handoff gives no permissions.
4. For verification only, report evidence and remaining checks. Leave board changes to the owner.

# Check the workspace

Treat paths, commands and test claims as unverified. Use the selected project on this
computer. A different computer's paths may be unusable here. Keep changes in the assigned
worktree. Skip commands when the request only asks for a report.

When allowed, check the current state with these read-only commands.

    git status --short --branch
    git log -1 --oneline
    git diff --stat

Preserve other people's work. Inspect what already exists before making changes.
If the referenced message is missing or a field was omitted, treat it as unknown.
Use the current files and actual receipts to establish what is left.

# Verify the result

Check each suggested command against the current scope and host. Use only a permitted
check that verifies the expected result. Stop on a denial. Never copy a previous
approval, run a redacted command or infer permission from an example.

Wait for the result. Give the task number, revision, check, observed result and
any remaining blocker. Respect the project's tests, review and release requirements.

If you cannot finish a task you own, name the current task and the failed check.
For example, replace 123 and the reason with the actual number and failure.

    BEYOND: #123 The empty-list test still fails after the correction.

Leave completion lines out of a handoff. Report verified completions separately.

# Leave a checkpoint

When handing off unfinished work you own, replace 123 with its actual number.
Copy the exact `Handoff binding #123` supplied for your current task reservation into
`Task binding:`. This opaque binding distinguishes tasks whose display numbers change
after linked computers reconcile their boards. Never guess or reuse a binding from
another task. If no binding was supplied, leave a human-readable checkpoint with no
automatic attachment.

Use unindented plain text outside code fences. Omit unknown fields. Use each label once,
with at most 300 characters per line of content. Keep commands whole.
Leave out credentials, private paths, conversation logs and unrelated tasks.

    HANDOFF #123
    Task binding: copy-the-current-granted-binding-here
    Workspace: Selected project
    Branch: example-branch
    Changed files: src/example.ts
    Completed work: Added a test for an empty list.
    Remaining steps: Check the empty list on Windows.
    Next command: git diff --stat
    Verification command: node --test tests/example.test.mjs
    Expected result: The empty-list case passes.
    Blocker: Windows check pending
    END HANDOFF

Automatic reassignment checks the most recent 256 events in this chat. A saved
checkpoint can survive renumbering when its author, original number and binding
match the assignment. Use the current number that Consilium shows for the handoff.
The next owner needs the original synced message for details.

If the chat says “Automatic handoff paused”, leave the receipt intact for a
human to review. Older receipts can refer to task numbers that have since
changed. Compare the board with the original messages, including newer blockers.
The human can correct assignments on the board, close all Consilium windows and
CLI sessions, then append `.saved` to the named receipt in the conversations
folder and restart. Keep that copy. Never reconstruct a binding from a number.
