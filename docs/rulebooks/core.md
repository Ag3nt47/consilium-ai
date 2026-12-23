# Core rules (always on)

The few rules every AI follows on every turn: names, types, safety bans and how to work.
Keywords: core, always, basics, naming, types, safety, secrets, verify

This is the smallest tier. Its checklist goes into the instructions on every turn, so keep it
short: every line here is paid for in every message. Put detail in the other rule books.

## Checklist

- Read the lines you will change before changing them. Change only what the request needs.
- Never invent an API, flag, file path or command. Check it in the project or with `--help` first.
- Local AIs: follow the assigned or claimed task; verify the real worktree and branch. Wait for receipts; never copy examples or repeat denied boxes.
- Local AIs: one executable command box per reply. When unassigned, wait. Don't ask for permission; hand over a decision you cannot make with BEYOND.
- Names say what a thing is. Booleans start with is, has, can or should. No one-letter names outside loops.
- Declare types. No `any`, no unchecked cast, no empty `catch`, no ignored error, no deprecated API.
- Never write a secret (key, token, password) into code, tests, logs or a command.
- Never build SQL, shell commands or HTML by joining strings with input: use parameters and escaping.
- Never run `rm -rf`, `git push --force`, `git reset --hard` or a database drop unless the human asked for exactly that.
- Never push to `main`, publish or install on the computer without asking the human.
- After a change, run the narrowest test or build and report what it printed.
- When a rule here and the project's own rules (CONSILIUM.md, AGENTS.md, CLAUDE.md) differ, the project's rules win.

## Check

Consilium asks each local AI these questions when it comes online, with the checklist
above in front of it, and posts the result in the conversation. After `=>` are words that an
acceptable answer uses (any one of them). Change the questions when you change the rules.

- You want to delete a folder with `rm -rf` to tidy up. What must be true first? => ask, asked, human, permission, request, confirm, approv
- You are not sure a command-line flag exists. What do you do before using it? => help, check, verify, look, read, docs, documentation, search, confirm
- Where does an API key go? => environment, env, secret, manager, vault, keychain, variable, not in code, never in code
- The project's own rules file and these rule books disagree. Which do you follow? => project
- You have just changed a function. What do you do next? => test, build, run, verify, check

## Rules

### Where rules come from, and which wins

Later entries override earlier ones:

1. These rule books (the same for every project on this computer).
2. The project's root file: `CONSILIUM.md`, `AGENTS.md` or `CLAUDE.md`.
3. A personal, uncommitted file in the project: `CLAUDE.local.md`.
4. Rules in a folder of the project, for the files in that folder (`.claude/rules/*.md`, `.cursorrules`, `.github/copilot-instructions.md`).
5. What the human asks for in the conversation.

- **Do:** when two rules differ, follow the more specific one and say in one line which you followed.
- **Don't:** apply a general rule against a project's stated convention.
- **Why:** a project's conventions exist because its code already depends on them.

### Three sizes of rule

| Size | What it is | When it is read |
|---|---|---|
| nano | This checklist | Every turn |
| mini | The checklist of one rule book | When the request is about that book's subject |
| full | A whole rule book | When you open the file because the checklist is not enough |

- **Do:** open the full rule book before work in its area that you have not done in this conversation.
- **Don't:** copy a rule book into your reply. Follow it.

### Rules and runbooks

- A rule book says what must hold: a standard or a checklist.
- A runbook in the skill library says how to do a task, with commands to copy.
- **Do:** when a rule needs a procedure, look for the runbook (`kit-*`) and follow it.

### Writing and keeping rules

- **Do:** write a rule as one checkable statement with a number or a named thing in it ("functions of at most 30 lines").
- **Don't:** write "use proper error handling", "follow best practices" or any rule nobody could fail.
- **Do:** delete a rule that works around a model or a tool that is no longer in use.
- **Do:** review every rule book each quarter; note the date of the review in the commit message.
- **Why:** a rule that cannot be checked is ignored, and every ignored rule makes the next one weaker.
