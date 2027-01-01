# Missions

A mission is one job you give the council and then leave. Press **Mission** above the message box,
say what should be done, and list what must be true at the end, one a line.

## Start from a template

Above the first question are four kinds of project: a **short film**, a **game with a trailer**, a
**3D model for a game engine**, and an **app, from idea to release**. Choose one, answer its few
questions and press **Write the mission**. It fills in the job, its steps and the "done when" list,
and you can change every word before you start.

A template is only words. It switches nothing on and approves nothing, and it asks the AIs for
original work. A game or an app needs a project folder; a film or a model does not.

## Continue in another conversation

Choose a local chat with the same project folder and open **Mission** with an empty draft.
Open **Continue a stopped or unfinished mission**, select the old chat and use **Draft continuation**.
Review or edit the goal and conditions before pressing **Start mission**. To begin again, choose **Discard draft**.

The source can also be this chat. Consilium offers stopped jobs and jobs with evidence gaps.
Running, completed, undone and mirrored jobs are left out. Both chats must still have the original
project folder when you start. A project default alone is insufficient.

The draft includes the original goal and conditions. A short summary identifies which conditions had
evidence and how many files and failed commands were recorded. If the goal would exceed its length limit,
the summary stays in the preview. The new job keeps the destination chat's permissions and checks
every condition again. Command output, previous approvals and the old transcript stay in the old chat.

## What happens

1. **Your files are saved first.** If the project folder is a Git repository, or holds some,
   Consilium keeps a copy of it as it is now, unsaved changes and new files included. Your branch,
   staged changes and stash are not touched. Files Git ignores are not part of it.
2. **The council works.** The AIs split the job into tasks, share them out and carry on by
   themselves, with the goal, the conditions and what already failed in front of them. Commands
   that failed are named so that nobody repeats them unchanged; this happens in every conversation,
   with or without a mission. A command that was cut off partway
   is named too, with the instruction to look at what it did before suggesting it again.
3. **What needs you still waits for you.** A mission approves nothing. With Auto-run off, each
   command waits for your click and the button says **Needs you**. With Auto-run on, commands run
   under the rules Auto-run always has.
4. **“Done” is checked.** An AI claims the end with a proof for each condition: a command that
   succeeded in a command box, or a file. Consilium looks for each in its own records. It also looks
   for tasks of this job still open and, with Auto-run on, reads the changed files for plain faults
   (a file that does not parse, a page that asks for a file nobody wrote) and runs the project's own
   checks. What is missing is sent back. After three looks the mission ends and the report names
   what is missing.
5. **You get one report:** each condition with its proof, the files and commits, the checks, the
   commands, the time and the tokens. A condition with only the AI's word behind it says **Not
   checked**.

## Undo

**Undo** puts back every file the mission changed. Files edited since it ended are left alone and
listed. Commits stay in the Git history. Undo cannot take back what left the folder: a push, a
message, an install, or a change outside the project.

It covers everything that changed in the folder during the mission, whoever changed it. If you
edited a file yourself while the AIs worked, that edit goes back too. The files as they were just
before the undo stay in the repository under `refs/consilium/mission-<id>-undone`.

Files get back the line endings they had, also where Git converts them (common on Windows). The one
exception is a file that mixed both kinds: it comes back with one.

There is no undo for a folder that is not a Git repository, or that holds more than 500 MB of files
Git does not know yet. The panel says so and gives the reason.

## Limits

- A proof shows that a command succeeded or a file exists. It does not show that the work is good.
- One mission at a time in a conversation, and one in a project folder.
- A mission starts on the computer that owns the conversation.
- The last ten missions of a conversation are kept, with their restore points.

`src-tauri/src/mission.rs` holds the rules and `src-tauri/src/restore.rs` the copies.

To give the council several jobs and leave, see the [night shift](NIGHT_SHIFT.md).
