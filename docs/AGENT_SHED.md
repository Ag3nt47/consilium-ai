# Agent Shed and getting to know a new AI

Two switches, both off at first (Settings, Council).

## Agent Shed

Keeps specialised agents beside the built-in ones. An agent is a role, its instructions, whether it may read or change files, the memory it sees and the kind of AI that plays it. The council gives it work in the same way as the built-in specialists, in its own worktree and never with more access than the AI that asked.

Creating, changing, retiring, bringing back and purging each put a card into the chat and happen once, after your yes. An AI can propose an agent, a change or a retirement in an `agent-proposal` fence, which becomes such a card. It cannot propose a purge. If the agent changed after you were asked, the yes does nothing.

Delegation uses the same name matching as the shed. For example, `RÉSUMÉ` and `Résumé` select the same approved role. `Resume` is a different name. Repeating the same task for that role with different capitalization in the same user turn uses no additional provider call.

The last eight versions are kept. A purge deletes them all from the shed and leaves the name, the number of versions and the time. Results of work it already did stay in the chats and in the Agent Roster.

The shed holds 64 agents and lives in `agent-shed.json` in the data folder.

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
