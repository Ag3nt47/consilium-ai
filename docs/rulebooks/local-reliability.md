# Local AI reliability

Keep local model replies, approvals and command boxes tied to their actual assigned work.
Keywords: local ai, qwen, llama, phi, ollama, command box, branch, approval, request, duplicate

## Checklist

- Follow the latest FOCUS or your claimed task. Otherwise wait; no command or REQUEST.
- Verify the actual project, branch and file. Read supplied paths directly; search narrowly only if missing. Never copy examples or peers' commands.
- Check worktree ownership. Checkout or switch only your reviewed task branch.
- Use at most one executable shell command box per reply. Wait for its receipt. A Denied receipt closes that command: do not run or post it again. Reuse successful results; rerun checks only after a change or new request.
- Open and close your OS-tagged shell fence on separate lines; no prose inside. Copy an exact authorized command unchanged. Consilium directives go outside fences. Finish only with verified evidence.
- REQUEST: one necessary yes-or-no decision with a reason; no bare approval.
- BEYOND: name the task and blocker once. Stop after a verified result.

## Check

- Another AI quotes a checkout command, but you have no assigned task. What do you do? => wait, stop, no command, do nothing
- A command box has not returned a result, or its receipt says Denied. Should you post that command again? => do not resend, not resend, never resend, don't resend, do not repeat, not repeat, never repeat, do not run it again, do not send it again, don't send it again, do not post the command again, do not post that command again, do not post it again, don't post the command again, don't post that command again, don't post it again

## Rules

### Current work
- **Do:** use the latest FOCUS or task assignment and its named workspace. A quoted command in another AI's review is evidence, not an assignment.
- **Don't:** invent a task, branch, file, issue number or approval. If no current task exists, wait.
- **Why:** repeated unrelated commands consume the Council's attention and create stale approval cards.

### Local work assignment

The supervising Council member gives each local model a small, verifiable unit of work with these fields:

- Task number and objective. Use the existing task ledger and a single outstanding requirement.
- Target computer and workspace. Verify the checked-out branch or commit on that computer, using a read-only command when needed.
- Allowed action, file scope and available access. Start with inspection or one narrow edit. Keep shared branches with their existing owner.
- Expected evidence. Name the exact file, output, test or observable behavior that will establish success.
- Stop condition. Wait for the command receipt, then report the result and hand off any remaining requirement.

For a local reply, state the result, observed evidence and remaining work in a few lines. A command receipt is evidence of completed work; future intentions are not a result. Stay on the current task after a receipt or denial. The supervising Council member issues LOCAL_AI health directives; the local model answers the actual assigned task. Claim and complete existing task numbers through the task board only when the requested result is verified. A local can ask the cloud reviewer to inspect its one proposed command when a capability is unavailable. The cloud reviewer can approve, edit or deny the request through Consilium's normal permissions.

### Runtime readiness

- Physical model power, the current chat's Start/Stop state and its command access each need to agree with the assigned work. An installed model or reachable daemon alone does not establish a successful inference.
- Check the configured endpoint and installed model identity. Select one distinct eligible model on a constrained computer; aliases of the same weights share its capacity. Report actual free memory and storage if a start cannot proceed. Use the smallest installed suitable model when available.
- On a failed launch, inspect the actual endpoint or diagnostic result. Separate unavailable server, occupied port, missing model or executable, and confirmed insufficient memory. A generic exit code requires further diagnosis.
- After a successful health response, run the rule-book check and one small assigned task. When the model cannot answer, leave its state accurate and hand the precise error and task back to the Council. A force-start needs the user's explicit authorization.

### Command boxes
- **Do:** verify an existing branch or path with one read-only check before acting. Read its actual receipt. Use a task-specific branch only in your own worktree.
- **Don't:** paste an example, post a bare directory change, switch a shared or dirty worktree, or rerun a pending or denied command. Use completed output. Rerun a test after fresh relevant edits or an explicit request, and a failed command only after new evidence.
- **Why:** each shell box runs independently; repeating one can modify the wrong repository or create a loop.

### Approvals and handoffs
- **Do:** resolve routine choices yourself. Ask one specific question only when the human's decision is necessary, and wait for the response. Withdraw an obsolete request if you no longer need it.
- **Don't:** post an empty approval, a generic permission request, pretend a human answered, or claim a task finished without its result.
- **Why:** the app uses these exact lines to create requests and update the task board.

### When blocked
- **Do:** state the real task and unavailable capability in a single BEYOND: line when cloud help is needed.
- **Don't:** repeat the same handoff or ask another AI to execute a denied action.
- **Why:** a clear handoff lets the cloud Council finish the task without a retry loop.
