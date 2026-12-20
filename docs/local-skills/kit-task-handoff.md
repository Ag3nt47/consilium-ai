# Resume a task from another AI

Continue unfinished work using the task handoff and verified repository state.
Keywords: handoff, resume, continue, fallback, exhausted, worktree, verification, task

## Read the handoff

Locate the task packet identified in your prompt. It should contain:

- Task ID and objective
- Workspace and branch
- Changed files
- Completed work
- Remaining steps
- Next command
- Verification command and expected result
- Any unresolved blocker

Treat missing information as unknown. Verify it against the workspace.

## Check before continuing

Run these commands from the specified worktree:

    git status --short --branch
    git log -1 --oneline
    git diff --stat

Preserve existing changes and continue from the first unfinished step.

## Verify completion

1. Run the recorded verification command.
2. Check its exit code and output.
3. Correct failures and repeat the check.
4. Record the actual result and commit SHA.
5. Mark the task done only after verification succeeds.

## Hand off unfinished work

Record the current task state, exact remaining work, next executable command,
and verification requirements. Include relevant file paths and errors.
Keep credentials and secrets out of the packet.

Use this plain-text format in your reply, replacing the example task number:

    HANDOFF #123
    Workspace: Unknown
    Branch: Unknown
    Changed files: Unknown
    Completed work: Unknown
    Remaining steps: Unknown
    Next command: Unknown
    Verification command: Unknown
    Expected result: Unknown
    Blocker: Unknown
    END HANDOFF

Use one line per field, up to 300 characters. Preserve complete commands.
For longer details, reference the original event or a workspace artifact.
Verify unknown fields and inspect oversized commands before execution.