# Workers

A worker is one AI doing a job in steps beside the conversations. Control Room, Direct, "Workers"
(`?workers=1` in the browser demo). Code: `src-tauri/src/workers.rs`, `provider_session.rs`,
`src/features/workers/`.

## What it may do

The switch is off by default and asks a second time, because the AI works unwatched. The person
writes the steps and starts the job; nothing an AI writes can. A job reads the project folder of the
open conversation, or edits files in it when the person ticks that AND that AI may edit projects in
Settings. That is checked again before every step. A worker never gets more than Edit, whatever the
AI has in the conversations. Claude Code and Gemini get no command tools that way; Codex can run
programs inside its own sandbox. Two jobs never work in one folder, or in a folder and one inside
it, when one of them edits. An AI in a conversation can change the same folder at the same time, as
several AIs there can already; the worker is told to read a file again before it changes it.

Choose **It may edit files** and **Goes on by itself after Consilium restarts** for each new job.
Both start off. Changing the worker, its permissions, the conversation or the project clears both
choices and keeps the steps you wrote. If a start fails, you can retry with the same choices for
the same worker and project.

Reordering the Council keeps the same worker, including the first one shown when the panel opens.
If that worker leaves the Council or loses permission to read the project, the draft stays in
the panel. Choose an AI under **Done by** before starting, even if the original worker returns.

## What survives

Each job is one file in `workers/`. A step is written down before it runs and after it ends.

| What happens | What the job does |
|---|---|
| No sign of life for the job's limit (3 to 14 minutes) | The run is ended and tried again, after 10 seconds, then 40 |
| A step failed three times | It stops and says so in the conversation |
| The AI's plan is used up | It waits for the reset. This costs no try |
| The AI needs an answer | It stops with the question. What the person adds becomes part of the step |
| Consilium closes or crashes | A normal exit ends the AI's program first. Finished steps stay finished. The job waits for the person, or goes on by itself if they ticked that |
| Consilium crashes each time | Every start counts as a try, so it ends after three |
| Stop in the job's conversation, or Stop all anywhere | The run ends within two seconds and the job is paused until the person goes on with it |
| The switch goes off | The run ends within two seconds and the job is paused |
| A job's file is damaged | It is left as it is and named in the panel |

A sign of life is what the AI's program itself reports: a tool, a phase, a passage of text.

### Before continuing a paused step

**Workers** shows the first step without a saved result. If the previous attempt is still ending in this session, **Go on** waits for it to finish saving. A worker with edit access may already have changed files. Review the project and **Steps and results** before continuing. **Go on** resets the attempt count for this step. If the final result arrived during the pause, you can close out the job without answering again.

The panel rechecks the saved job when you choose **Go on**. If it sees a different step, question, attempt or project, it clears the old draft and asks you to check the new state. The engine compares the saved job again while holding the job write lock. If another session is still finishing an attempt or the job changed after the panel checked it, the engine leaves the job untouched. Review the refreshed step before trying again.

### Checking a worker after a crash

Each job holds an operating system lock while it runs. Consilium saves a separate launch record
for a worker's program. At startup and before another attempt, it checks the original app instance,
the creation time of the program and a unique launch marker. It can stop the verified program only
after the previous owner is gone. A reused process number alone cannot authorize a stop.

Windows starts the launcher suspended and places it in a private job before it can run. Closing
the job ends its children too. On Unix, a process still in the worker's group after a short wait
blocks a retry. macOS can deny permission to stop an abandoned program. If the app cannot confirm
the prior run has ended, the job stays on hold for review. Finished steps stay saved.

### When the launch record is incomplete

A crash can interrupt the write of `workers/<job-id>.program` before the worker's process ID
(PID) is saved. The **Needs you** message identifies that file. **Go on** repeats the safety
check. **Stop for good** ends the job but cannot clear an uncertain record. Until it is resolved,
other jobs that could make conflicting edits to the same folder also wait.

1. On the computer running the job, open **Local AIs → Show the work log → Open the log's folder**.
   Go up one level from `logs` to Consilium's data folder. In `workers`, match the exact ID in
   the message to the job's `.json` and `.program` files. Keep these records private.
2. Pause other jobs using the folder. Quit Consilium and any terminal sessions using that profile.
   Verify that the worker, its launcher and any programs it started have exited. A PID alone
   can belong to a different program. Never stop a process based only on that number.
3. If the record is unreadable or has no PID, save your work and restart the computer with
   Consilium closed. Keep the app and its workers from starting again while you verify that
   no session is using the project or the profile. If you cannot confirm this, leave the files
   untouched and get help from the computer's administrator.
4. Only after confirming the previous run has ended, move the single incomplete `.program` file
   into a private backup folder outside `workers`. Leave the job's `.json`, its `.worker-lock`
   and every other record in place. If the file changed during your checks, stop and verify it again.
5. Reopen Consilium and review the interrupted step and project changes before selecting **Go on**
   in **Control Room → Workers**. A job stopped for good can instead be removed from the list.

The [installed Linux launch-record trial](WORKER_LAUNCH_RECORD_TRIAL.md) checked that a
missing PID kept a nested project on hold across startup while an unrelated job advanced.

## Cold and warm

Claude Code (`--resume`) and Codex (`exec resume`) can go on with the session of the step before.
Such a step starts warm and gets only what is new. All others start cold and are told what the steps
before brought. After a failure or a hang the next try is cold. Every try is measured, to the first
sign of life and to the end. The panel compares the middle values of the final attempts that saved
a result. An answer asking for help does not count as a completed step, even when a later attempt
succeeds. The fixtures in `tests/worker-recovery.test.mjs` cover a late result, replaced questions,
changed attempts, partial edits and blocked replies.

For this, those two programs keep the session in their own folders on this computer. All other work
in Consilium still asks them to keep nothing.

The initial tests used a made-up AI and a script in place of Codex. A later [installed Linux 0.6.22
trial](CHECKPOINT_RECOVERY_TRIAL.md#persistent-worker) resumed the real Codex CLI's saved session
with a scripted loopback adapter to a local Qwen model. The final warm attempt took 9,983 ms;
this does not establish comparable cold/warm latency, provider quality or reliability. No paid
provider was used.

## Document 4 verification

[Persistent workers and stall recovery](UPGRADE_STATUS.md#document-4-consilium-app-improvementsdocx)
remains partly verified. Codex reproduced both choices carrying over to a different worker on
`61d59c6`. After the change to `src/features/workers/WorkersPanel.tsx`, run
`node scripts/check-worker-start-ui.mjs` with Playwright and Chromium to repeat the check.
The Linux Chromium trial used simulated workers. It covered switching workers and projects,
changed permissions, a refresh, a refused start and the options sent for two successive jobs.
The fixture now also checks reordering, removal and reselection. Those additions still need
a Chromium run. `tests/worker-recovery.test.mjs` checks the selection rules independently.
A temporary-profile restart/checkpoint trial is documented in
[WORKER_RESTART_TRIAL.md](WORKER_RESTART_TRIAL.md); it covers the save boundary, exact
unfinished step and refusal after a project or checkpoint change.
The installed Linux 0.6.22 checkpoint trial covered a restart from queued jobs, but it did not
exercise the panel. Current installed restart and panel acceptance, other platforms and comparative
cold/warm timings with real providers still need a trial.
