Resume a numbered task using the previous owner's checkpoint and current evidence.
Keywords: handoff, checkpoint, resume, reassignment, fallback, exhausted, verification, task

# Check the assignment

1. Use the task number reserved for this turn. Check the current board for your ownership.
2. Use the previous owner's notes that Consilium attached to that reservation.
   After a sync, the original message may show an older number. Never match by number alone.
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

# Leave a checkpoint

When handing off unfinished work you own, replace 123 with the number granted for this turn.
Copy the exact `Handoff binding #123` supplied for your current task reservation into
`Task binding:`. Keep that number and binding together. Never copy a binding from a
previous turn, even if you own the same task again. If no binding was supplied,
leave a human-readable checkpoint with no automatic attachment.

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

Automatic reassignment checks the most recent 256 events in this chat. Consilium
checks the previous owner, original number and binding for that assignment.
If sync renumbers task #123 to #140, Consilium can show the verified notes under
#140. Leave the original message unchanged. The board stores only a reference.
If the original message is missing or the match is ambiguous, verify the work
from current files and receipts. Never apply the notes to whoever now holds #123.

If the chat says “Automatic handoff paused”, leave the receipt intact for a
human to review. Older receipts can refer to task numbers that have since
changed. Compare the board with the original messages, including newer blockers.
The human can correct assignments on the board, close all Consilium windows and
CLI sessions, then append `.saved` to the named receipt in the conversations
folder and restart. Keep that copy. Never reconstruct a binding from a number.
