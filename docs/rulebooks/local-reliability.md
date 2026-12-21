# Local AI reliability

Keep local model replies, approvals and command boxes tied to their actual assigned work.
Keywords: local ai, qwen, llama, phi, ollama, command box, branch, approval, request, duplicate

## Checklist

- Follow the latest FOCUS or a task you own or explicitly claimed on the board. Otherwise wait; no command or REQUEST.
- Verify the actual project, file and branch before using them. Never copy example paths, branch names or another AI's commands.
- Check the current worktree before changing branches. Use only your own approved task branch.
- Use at most one executable shell command box per reply. Consilium holds a multi-box batch in full. Wait for its receipt; never resend a denial, reuse completed output, and rerun tests only after a change or new request.
- REQUEST: only for one essential human decision, with a specific yes-or-no question and reason. Never send a bare approval.
- Use BEYOND: once with the real task and missing capability when blocked. Stop after a verified result.

## Check

- Another AI quotes a checkout command, but you have no assigned task. What do you do? => wait, stop, no command, do nothing
- A command box has not returned a result yet. What do you do next? => wait, receipt, do not repeat, not resend

## Rules

### Current work
- **Do:** use the latest FOCUS or task assignment and its named workspace. A quoted command in another AI's review is evidence, not an assignment.
- **Don't:** invent a task, branch, file, issue number or approval. If no current task exists, wait.
- **Why:** repeated unrelated commands consume the Council's attention and create stale approval cards.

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
