# Night shift

A list of jobs the council works through while you are away. Open it from **Mission**, or with **Night Shift** in the command menu.

## Set it up

1. Open the chat where you work on the project. Its folder has to be one Git project with at least one commit.
2. Allow commands in the night shift's copies. Without that every job would wait for you, so nothing starts before you do.
3. Choose limits: jobs, minutes for one job, and tokens a night.
4. Add jobs, or press **Start now**. With **Start by itself every night** it begins in the hours you choose, once a night.

Consilium has to be open and the computer awake.

## Where jobs come from

- **You.** These go first, in the order you added them.
- **The project's own to-do list,** if you allow it: `.consilium/todo.md`, `docs/UPGRADE_STATUS.md`, `TODO.md`, `docs/TODO.md`, `ROADMAP.md`, `docs/ROADMAP.md` or `self-improvement/ledger.json`. Entries that need a decision, an account or a device are shown with the reason and never taken by themselves. An entry is taken once.
- **One idea of the council's own a night,** if you allow it. It has to show the fault or slow spot with a command first, and the improvement with the same command afterwards. "Nothing worth changing" is an accepted answer.

This is also how Consilium can work on itself: point the chat at a clone of its repository and allow the last two.

## What happens to a job

1. It gets a chat of its own and a copy of the project whose links to anywhere else are taken off. A plain `git push` there has nowhere to go. Your uncommitted changes are not in the copy, because Git has not got them.
2. It runs as a [mission](MISSIONS.md): "done" counts only with proofs, and the project's own checks run.
3. Consilium commits the result, and an AI other than the one that claimed it reviews the change. What it finds goes back as the reason for a second try.
4. The finished work comes into your project as a branch, `consilium/night-...`. **See the changes** shows the old and new text side by side. You merge it, or throw it away. You can also let Consilium merge it, which it does only if a check passed, the review passed, and your project is still at the commit the work began from with nothing uncommitted.

Nothing is pushed or published by the night shift.

## Jobs side by side

One job at a time is the default. With **Jobs at the same time** at two or three, a list is done sooner and your allowance is used as much faster. Each job is told which files the others have changed and to leave them alone. With file claims on and two copies visible to a profile, each recorded changed file takes a nonblocking advisory lock in Git's common directory. The working file remains writable. Another Consilium profile or process reports contention against its own matching recorded claim until that lock is released. An inaccessible lock is reported separately. Notices are deduplicated and disabling the feature releases only the current profile's leases. This protects cooperating Consilium jobs; programs that do not honor advisory locks can still write the file and must not be treated as coordinated.

When finished jobs change the same files, the panel and the report say which. Merge one, then run the project's checks before merging the other. A merge that conflicts is refused, and your project stays as it was. If Consilium merges by itself, it merges only the first of the jobs that began from the same commit, and leaves the others to you.

When the cloud AIs run out of their allowance, a job goes on with a local AI in the council, in the same copy. If you ranked local models under local AI preferences and all of them are off, the best one is switched on. If nobody can work, the job waits: that time does not count towards its minutes, and it is no failed try. Cloud AIs are asked first again as soon as they are back. A job finished by the only AI left has no second AI to review it, so it is never merged by itself.

A council of only local AIs does one job at a time, and after a job was set aside no second one starts until one has passed.

## What it learns

A line starting with `LESSON:` in an AI's answer, and the reason each failed try failed, are saved on this computer. The newest eight for a project are given to each new job there, to be checked before they are relied on. You can read them and forget them all. The window also shows how many jobs passed at the first try, and how many did before that, once there are enough to compare.

## When it stops

- **Stop** in a job's chat, or **Stop all** anywhere, ends the shift. The job goes back on the list and goes on in the same copy next time.
- The night, the jobs or the tokens you allowed are used up. A turn that is running is finished first, so a limit can be passed by one turn. An AI that does not report its tokens is not counted.
- Three jobs in a row could not be finished.

Before a job starts, it waits while the AIs are at work in your other chats. A job that goes quiet for six minutes is asked to go on, up to three times. If the same files come back a third time, the AIs are undoing each other, and the job starts again from the project as it was. A job that fails twice is set aside with the reason. After a restart of Consilium it goes on where it was.

When it ends, a report is in the chat where you set it up.

## Commands

The permission to run commands holds in the jobs' own chats and ends with the job or the shift. There, every AI is held to the rule for local models: command boxes that install, publish, need administrator rights or may destroy something wait for you, and so do calls to MCP tools. The job then waits for your answer and the next one starts.

**This rule covers command boxes.** An AI with **Full capacity** can also run its own tools without a box, in the night shift as in any chat. The copy keeps your project apart; it is not a sandbox. If that is too much, take Full capacity off before you start.

## Not there yet

- Advisory locks now protect recorded files between cooperating Consilium jobs that run side by side. With [Keep work in copies out of each other's files](SELF_MAINTENANCE.md) on, a job that holds a file of another does not count as finished. Programs that ignore advisory locks, and the period before a first change is recorded, still require the existing review and completion guard.
- Nothing is released or pushed by itself. That stays yours.
- A review is another AI's reading of the change. It finds faults; it does not prove there are none.
- The night shift has been tested with scripted AIs, and not yet through a whole night with real ones.
