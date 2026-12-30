# Bugs/Fixes found

An AI that builds one thing often has to repair another first. This list keeps those repairs until they are on main.

Control Room → **Bugs/Fixes found** opens it (`?fixes=1` in the browser demo). `consilium fixes` prints it in a terminal. Two switches under Settings → Council, both off at first:

| Switch | What it does |
|---|---|
| Keep a Bugs/Fixes found list | The AIs are told to commit such a fix by itself and to report it in their reply. A note in the chat says that it was put on the list. |
| Push checked fixes to main | Consilium takes each fix on the list to main without asking each time. |

## What an AI writes

````text
```fix-found
{"title":"Upload retries never stop","detail":"The limit was read after the loop","commit":"4be19d07a2"}
```
````

Without `commit` it is an open bug, and the AIs working in that project are reminded of it. The same title with a new commit brings the entry up to date. `repo` names another repository. It counts only when it is one of the project's own, or Consilium's source as chosen under Settings → Updates.

## The way to main

1. The commit is held in the project by `refs/consilium/fixes/<id>`, so it outlives its branch.
2. Once the chat's turn is over, the newest main is fetched and only that commit is put on top of it, in a copy of the project.
3. The project's checks run there. What passes is pushed, never by force. A note in the chat gives the commit.
4. When the origin is out of reach, or main moved on meanwhile, it is tried again every five minutes.

Some fixes do not go by themselves. They stay on the list as **Needs you**, with the reason:

- A check fails, or not every check could run.
- The commit does not fit on the newest main without other work.
- It touches `.github`, Git hooks, `.consilium` or the scripts of a `package.json`.
- It holds something that looks like a secret.
- It is a merge, or older than the conversation.
- The AI that reported it may not change files.
- The origin refuses the push, for example because main is protected.

**Push to main** in the panel sends one fix after the same steps. With it you may also send a fix that no check could speak for, or one from an AI that may only read. The other reasons still hold.

## Good to know

- The checks run what the AI wrote, on this computer and with your rights. A weakened test would pass.
- Your open files and branches are not touched. When main had moved on, the fix has another commit id there, and `git pull --rebase` leaves your copy of it out.
- The list belongs to this computer. It is not sent to linked computers or added to the project.
- Models on this computer are not told about the list, because their instructions are short.

Tested with made-up AIs and local Git projects. It has not been used with a real GitHub repository or in an installed app.

Code: `src-tauri/src/fixes_found.rs`, `src/features/fixes-found/`. Tests: `fixes_found_tests.rs`.
