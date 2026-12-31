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

### Checking a worker after a crash

Each job holds an operating system lock while it runs. Consilium saves a separate launch record
for a worker's program. At startup and before another attempt, it checks the original app instance,
the creation time of the program and a unique launch marker. It can stop the verified program only
after the previous owner is gone. A reused process number alone cannot authorize a stop.

Windows also places the worker in a private job that closes with Consilium. On Unix, a process
still in the worker's group blocks a retry. If the app cannot confirm the prior run has ended,
the job stays on hold for review. Finished steps stay saved.

## Cold and warm

Claude Code (`--resume`) and Codex (`exec resume`) can go on with the session of the step before.
Such a step starts warm and gets only what is new. All others start cold and are told what the steps
before brought. After a failure or a hang the next try is cold. Every try is measured, to the first
sign of life and to the end, and the panel compares the middle values.

For this, those two programs keep the session in their own folders on this computer. All other work
in Consilium still asks them to keep nothing.

The tests use a made-up AI, and a script in the place of Codex for the session. No job was run with
the real programs, because that spends someone's plan. So how much faster warm starts are is not
known here; the panel shows it from real use.
