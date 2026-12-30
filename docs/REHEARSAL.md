# Rehearse a change on a copy

Tries a command or a patch on a copy of the project, with a check before and after it, and shows every file that came out different. The real project is not touched until you take the outcome over. Off until you turn it on.

## How it goes

1. Open "Rehearse a change". Pick a command box or a ```diff from the chat, or write one, and give a check such as `npm test`.
2. Consilium counts what it would copy and refuses what cannot be tried safely.
3. The system's own dialog shows the command and the check in full. You allow them once.
4. The check runs, the change is made, the files are compared, and the check runs again. The copy is then deleted.
5. "Make these changes in the project" lists the files in a dialog and writes them after your yes. It is refused if one of those files was changed since the rehearsal began, or if the change made links. The old files stay in the rehearsal's folder.

## What the copy has

The files that Git tracks or would track, with uncommitted changes, and the Git history without any remote, so a push has nowhere to go. "Copy what Git ignores too" adds installed packages and builds. Links are left out. The limit is 150,000 files or 4 GB.

## A copy is not a sandbox

The command runs as you. It can use the network and reach other folders. What is done about that:

- A command that names the real project's folder or asks for administrator rights is refused.
- The real project is looked at before and after. If one of its files changed meanwhile, the result says so first and is never called good.

It does not see a change elsewhere on the computer, and it does not list a file whose rights alone changed. Do not rehearse a command you would not run.

Code: `rehearsal.rs`, `src/features/rehearsal/`. Browser demo: `?rehearsal=1`.
