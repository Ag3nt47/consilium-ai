# Deferred self-maintenance and local continuation

Status: the first part is built, as the [night shift](NIGHT_SHIFT.md) in 0.5.0. It works through a project's own list, does each job apart, checks and reviews it, learns from failures and goes on after a restart. The owner sets it up for a clone of Consilium like for any other project.

Built since then, each behind its own switch ([self-maintenance](SELF_MAINTENANCE.md)): a shift that begins by itself when the council is idle, a durable checkpoint that carries a job to a local AI and back (tested with made-up AIs through an empty allowance, a restart and the way back), and one owner when two linked computers take the same entry.

Not built, or not shown to work yet: merging to the shared main branch and releasing by itself (the owner keeps that), and the acceptance checks at the end of this document, which need real AIs and linked computers.

The shared task-board audit is a separate, bounded maintenance feature. It checks for duplicate records periodically, keeps the evidence for compatible explicit merges, and gives the Council existing task numbers to review. The rest of this document is the original plan.

## Idle self-maintenance

- Give the owner an explicit automatic self-maintenance setting for Consilium itself. When enabled, an idle council should initiate a maintenance cycle without waiting for a human message, while yielding to human-assigned work, active commands, and pending installations.
- Read the latest upgrade status ledger represented in global Settings, the existing Council task board, the self-improvement ledger, open pull requests, and current test results. Select one feasible outstanding item and keep its original identity; avoid duplicate tasks and work already owned by another AI or linked computer.
- Once the feasible upgrade checklist is complete, keep finding bounded, evidence-backed improvements in performance, security, reliability, new functionality, accessibility, and the user interface. Create new checklist entries with the evidence and intended verification instead of making changes simply to create an update.

## Cloud-to-local continuation

- Prepare the maintenance task for either cloud or local execution from the beginning. Keep a durable checkpoint with the task identity, repository and worktree, base and current commits, requirements, completed steps, changed files, tests and failures, blockers, and the next action.
- When cloud usage limits are reached, hand the same task and checkpoint to an eligible ranked local model. Reuse the local AI rulebooks, focus, memory budget, permission controls, native command handling and work checks. Continue existing work instead of restarting the task or losing the evidence. Honor explicit Stop and power preferences, including stopped Qwen instances.
- The 0.3.85 ranked local fallback source distinguishes an explicitly stopped participant from a physically unloaded standby model. Admission respects actual memory, cooldown and user stop state, and releases an automatically owned idle fallback when cloud capacity recovers. Verify end-to-end cloud exhaustion before an idle maintenance round and during a running task, including restart and cloud recovery, when the deferred self-maintenance scheduler is implemented.

## Verified implementation and delivery

- Keep one durable maintenance owner and one bounded task in flight across linked computers. Resume the same worktree and checkpoint after an application update, process restart, network loss or quota reset.
- Implement in an isolated repository worktree. Use the existing relevant tests, security checks and cross-platform CI, and retain the review and verification evidence. Integrate only verified changes to main and use the existing versioned release, installer verification, automatic installation and restart path.
- A completed task must have real implementation and verification evidence; a failed, interrupted, externally blocked, or awaiting-review task remains open. Avoid repeating unsuccessful work or spending cloud/local resources while there is no safe, useful action available.

## Acceptance checks

- With maintenance enabled and the council idle, observe it select a real open Settings ledger item without a human prompt, begin the scoped work, and keep the checklist current.
- Exhaust the cloud allowance during an active task and before a new maintenance task. Verify that a permitted local standby resumes the actual checkpoint, an explicitly stopped model stays stopped, and cloud recovery preserves the work.
- Complete the feasible ledger and verify a new improvement arises from measurable evidence, with a testable goal and a verified release rather than a fabricated completion.
- Disconnect and reconnect a linked computer and restart the app during work. Check durable task identity, no duplicate work or execution, and successful recovery through the normal update pipeline.
