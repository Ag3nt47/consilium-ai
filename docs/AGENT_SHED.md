# Agent Shed and getting to know a new AI

Two switches, both off at first (Settings, Council).

## Agent Shed

Keeps specialised agents beside the built-in ones. An agent is a role, its instructions, whether it may read or change files, the memory it sees and the kind of AI that plays it. The council gives it work in the same way as the built-in specialists, in its own worktree and never with more access than the AI that asked.

Creating, changing, retiring, bringing back and purging each put a card into the chat and happen once, after your yes. An AI can propose an agent, a change or a retirement in an `agent-proposal` fence, which becomes such a card. It cannot propose a purge. If the agent changed after you were asked, the yes does nothing.

Delegation uses the same name matching as the shed. For example, `RÉSUMÉ` and `Résumé` select the same approved role. `Resume` is a different name. Repeating the same task for that role with different capitalization in the same user turn uses no additional provider call.

The last eight versions are kept. A purge deletes them all from the shed and leaves the name, the number of versions and the time. Results of work it already did stay in the chats and in the Agent Roster.

The shed holds 64 agents and lives in `agent-shed.json` in the data folder.

### Installed delegated-role acceptance (0.6.26)

The [Windows hosted acceptance](https://github.com/Ag3nt47/consilium-ai/actions/runs/53263278016/job/164946934371) on Jan 2, 2027 UTC installed the published 0.6.26 Windows setup from tag `5e1733558a97f1fe9a0ccc84707db8e9315d4fbd` (digest `077d501dec7a01d2c9f6c4a7525e0d4e3c88bb8ab8711af680332d3e679ba502`). The executable remained unchanged across the trial (SHA-256 `2093d007b9c5b655149e1dfcb4e4c8884e55462ebb06dc68b2b5d25b69dade35`). A synthetic local Council member proposed a chat-only role; the native Windows inbox showed the exact pending proposal with no role saved before the person's simulated explicit button approval. It subsequently delegated one task in a fresh CLI process to the approved role. Consilium read the selected project’s notes and reserved a separate clean Git worktree, then delivered a new project-specific tag in the specialist prompt. The scripted specialist returned the project-specific answer and recorded 17 tokens. It did not directly open files; the checker verified the original and isolated worktree files. The parent acknowledged the report. The checker verified one task and approval, separate worktree and unchanged executable. Four focused grader checks passed. Seven original lifecycle/role discovery, invalid-proposal and stale-approval tests passed in the [exact v0.6.26 push CI](https://github.com/Ag3nt47/consilium-ai/actions/runs/53238763223) on Windows, Ubuntu and Intel macOS.

This verifies the original Phase 24 condition: an approved custom role completed a delegated task from start to finish in an actual installed application. The provider was scripted and local, not a live AI account. The trial does not establish linked registry sync, macOS GUI approval, accented role names or long-path Windows worktrees; the original local-only registry/purge history semantics remain in effect. The trial sources are in [#965](https://github.com/Ag3nt47/consilium-ai/pull/965), whose broader general CI is separate.

The [#961 native regression](https://github.com/Ag3nt47/consilium-ai/actions/runs/53262716427) checks accented role lookup and a long Windows worktree path, including refresh of a clean copy and preservation of pending changes. The installed acceptance above used a different short, ordinary role. These source checks do not replace an installed long-path or Unicode role trial.

## Getting to know a new AI

When an AI joins the council, the panel marks it as new. Nothing is asked until you press the button, because the questions use its allowance. It is asked up to four short questions, with no access to files:

1. Does it repeat a code from its instructions and add two numbers, in the exact form asked for?
2. Does it write a command in the fence that Consilium can offer you?
3. Does it find a mark at the beginning and at the end of a long text? If not, it is asked once more with a third of the length.

What an AI says about itself is not asked, since a program cannot check it. One run is one sample, not a benchmark: ask again when a result looks odd, or when the panel says that it uses another model now.

From then on:

- It is reminded in every chat of what it missed. Reminders and briefing stop when it is set to another model, until you ask it again.
- For its first three answers in a chat it is given a briefing: its access, who else is in the council and what you asked before. The briefing is at most a tenth of the length it was seen to hold.
- The skill vault, the project map and the Agent Shed reach it like everyone else, each while its own switch is on.
