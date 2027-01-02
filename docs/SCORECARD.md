# Scorecard

The scorecard shows what each AI in a council has done on this computer over the last day, week
or month: how often it answered, how long it took, the tokens its provider counted, the tasks it
took and finished, and how its command boxes ended. Under the table it says, in plain words, what
those counts support about who has finished the tasks it took.

Open **Usage → Scorecard** to compare the council in the open conversation. To inspect a
particular choice, open **Control Room → Route each message by results → Decisions** and choose
**Scorecard** beside a routed message, completion check or local hand-over. The comparison
starts from that decision's conversation and marks its selected AI, including a former member.
If the conversation no longer has a project, the window says it is counting all conversations.
The figures reflect the time window you choose today.

You can also let Consilium use the project’s task history to break a tie when it chooses one AI
to check a finished board. This is off by default.

Recording a completion check in **Decisions** requires **Route each message by results**. Hand-over entries
also require **Keep a log of hand-overs for fine-tuning**. These switches keep their own
settings. Opening a scorecard does not turn either one on.

## What Consilium does, and what it never does

- It **counts only what is already written down** on this computer: the conversations, the task
  board's notes in them, the local work log, and one new log of how long cloud AIs took (below).
  Task kinds are estimates based on current board titles.
- The counts and the suggestion stay on this computer. They never enter a prompt, go to a linked
  computer or appear in an export.
- The optional tie-break applies only to a completion check that Consilium was already going to
  start. It never reroutes a user message or changes the choice of a hand-over target.
- It **shows no cost**. Consilium holds no price for any AI and no provider's cost figure is
  kept, so there is nothing to multiply the tokens by. No price is invented.
- It **does not rank**. Different AIs are given different work, so a share of finished tasks is
  not a fair comparison by itself. The window says so, counts the open conversation's project
  apart from everything else, and gives no share at all from fewer than five samples.

## The figures

Each row is one AI of the open conversation's council. Every figure is shown with the count it
rests on.

| Column | What it counts | Where it is read from | Shown as a share or a typical value from |
| --- | --- | --- | --- |
| Turns: answered | Messages the AI posted in a conversation. A pass ("nothing to add"), a stopped turn and a copy of a message from a linked computer are not counted. | The conversations' logs | (a count) |
| Turns: could not answer | Turns that ended with "*Name* couldn't answer: …". | The conversations' logs | (a count) |
| Time to answer: typical | The middle value (median) of the time from the request going out to the AI's reply, over turns it replied to. For an AI that works with its own tools this includes that work. A review of a local AI's proposal is left out. | Cloud AIs: `logs/cloud-turns.jsonl`. Local AIs: `logs/local-work.jsonl` | 5 timed turns |
| Time to answer: slow end | The time one turn in ten went beyond (the 90th percentile, nearest rank). | The same | 10 timed turns |
| Tokens in, out | Input and output tokens as the AI's own tool reported them, summed over the turns that reported any, with the number of those turns. Hidden replies and passes count: the tokens were spent. | The conversations' logs | (a count; "not reported" when no turn reported any) |
| Tasks it took | Tasks on the task board the AI took, was handed, finished or marked blocked in the window; each task once, by where it stood at the end. "Finished" is marked done on the board, by the AI or by the person: nobody need have checked the work. | The note Consilium posts in a conversation for each change to the board | 5 tasks, for "n of m finished (%)" |
| Tasks: handed on, blocked | Tasks the AI gave to someone else, and tasks it last marked blocked. | The same notes | (counts) |
| Tasks: reopened after done | Tasks the AI reported finished that were then reopened, by anyone. | The same notes | (a count) |
| Command boxes: run | Command boxes and MCP tool calls of the AI that were run, from the result that went back to it. | The conversations' logs | (a count) |
| Command boxes: ended in an error | Of those, the ones that ended with an error code, a signal, the ten-minute limit, or a tool's own error. Reports from older builds that say nothing about the ending are counted as run and left out of the share. | The same | 5 run boxes with a known ending |
| Command boxes: denied | Boxes the person denied instead of running, and a local AI's boxes a cloud AI's review denied. | The conversations' logs | (a count) |
| Local work log (local AIs) | Typical speed in tokens a second; turns in which Consilium sent the reply back or held part of it; hand-overs to a cloud AI; turns whose finished work failed the project's check. | `logs/local-work.jsonl` | 5 turns with a speed, 5 turns |

Below the minimum a figure reads **too few to say**, with the counts beside it ("1 of 4 finished;
5 tasks needed"). The minimums are `MIN_SAMPLES` and `MIN_TAIL_SAMPLES` in `src/scorecard-figures.mjs`.

The **window** is Today, 7 days or 30 days, in whole days of this computer's time: 7 days is
today and the six days before it. **Counted from** is the open conversation's project (every
conversation with the same project folder) or every conversation on this computer. The project
is the default when the conversation has one.

Changing conversations or time windows hides the previous figures and pauses **Copy summary**
until the new records arrive. If a read fails, choose **Refresh** to retry. Saving a timing
preference or clearing the log refreshes the conversation and window you have open when it finishes.

**Task kind** filters the task column and completion comparison, including in Copy summary.
Times, tokens, command boxes and other turn measurements still cover the whole selected window
and project. Each kind needs its own five tasks per AI before a share is shown.

Kinds are estimates from the current board. Consilium matches task numbers from the existing
counts to current titles and uses its English keyword rules for Code, Data, Reasoning or Writing.
Other includes unrecognized titles. Unavailable covers removed tasks, an unreadable board and
tasks beyond the read limit. Changes to titles or numbers can affect earlier comparisons.
This lookup reads at most an 8 MiB board and checks the first 256 characters of up to 200
matching titles, highest numbers first. It adds no log, sends only grouped counts to the
window and does not affect routing.

### What is not measured

- **Cost.** No price is stored, so none is shown.
- **Whether finished work was right.** A task counts as finished when it is marked done. The only
  signs of work that did not hold are a task reopened after done, a command that ended in an
  error and, for a local AI, a failed check.
- **Tokens of AIs whose tool reports none.** Their cell reads "not reported".
- **Time before this version.** Cloud turns were not timed until the timing log existed, so the
  time column fills in from the day this version was first run. Everything else is counted from
  records that older versions already wrote.
- **Another computer's work.** A linked computer's own turns, command results and board notes are
  its record: copies of them in a shared conversation are not counted here.
- **Old tasks' beginnings.** Only notes inside the window are read, so a task taken before the
  window and finished inside it counts as taken and finished; one taken before and never touched
  again does not appear.

## The suggestion

Under the table, **What the figures support** is built from the same rows:

- With at least two AIs that each took five or more tasks, it gives their counts ("In
  trail-guide over the last 7 days, Claude finished 14 of the 16 tasks it took; Gemini 3 of 9.")
  and then says whether the gap is more than chance would usually explain.
- The test for that is deliberately cautious. For each AI the share of finished tasks is given a
  range it could plausibly lie in for that many tasks (Wilson's interval at 90%). One AI is said
  to be ahead of another only when their ranges do not overlap. Otherwise the line reads "small
  enough to be chance … so these figures do not pick between them."
- AIs with fewer than five tasks are listed as too few to say, with their counts. When no AI has
  five, the whole suggestion is that one sentence.
- When two or more AIs have a typical time to answer, those are listed, fastest first.

The suggestion describes the records in the selected window. Changing the window, scope or task kind has
no effect on automatic checks.

## Tied completion checks

Turn on **Use the scorecard for tied completion checks** under **Usage → Scorecard** or in
the Control Room. This setting is independent of routing and timing cloud turns.

When the task board reaches 100%, the usual rules decide which AIs are eligible to check it.
Consilium still favours a cloud AI and the most remaining plan allowance. A local favourite or
fallback list takes precedence. Only a tie in the preferred group can use the scorecard. A known
zero allowance is never a reason to choose a different AI. AIs with unknown allowance are
compared only with others whose allowance is also unknown.

Each tied AI must have taken at least five tasks in the project over the previous 30 days.
One AI must have a 90% Wilson range for the share finished entirely above every other tied AI’s
range. Otherwise the usual council order decides. The check starts no additional turns. A task
marked finished may still contain mistakes, and different AIs may have been given different work.

The comparison uses only local task board notes, including reopenings, in chats assigned to the
same project. It includes all task kinds and never consults current board titles. Chats with no explicit folder use the configured default folder. It does not read
the timing log or the local work log. Without a project, readable history or a complete scan
within 32 recent project chats, 8 MiB per chat and 16 MiB in total, Consilium keeps its usual
choice.

Refresh the scorecard to see the last selection and its reason in this chat while the setting
was enabled. These explanations stay in memory for up to 64 chats until the app exits. The
normal completion request names the chosen AI without disclosing the comparison.

If routing is also on, **Decisions** records the target and whether the scorecard broke the tie.
The counts and detailed explanation stay out of that log. When inspecting an older decision,
the latest check shown under the switch may refer to a later event.

## The timing log

The one record this feature adds. A conversation already keeps what a cloud AI said, its tokens
and its error; it did not keep how long the AI took. Each time a cloud AI is asked, one line is
added to `cloud-turns.jsonl` in the `logs` folder of Consilium's data folder:

| Platform | Folder |
| --- | --- |
| Windows | `%APPDATA%\io.github.ag3nt47.consilium\logs` |
| macOS | `~/Library/Application Support/io.github.ag3nt47.consilium/logs` |
| Linux | `${XDG_DATA_HOME:-~/.local/share}/io.github.ag3nt47.consilium/logs` |

A line holds exactly these fields:

```json
{"id":"277a7907-a3c3-4699-876b-7430d5a0133e","ts":1798217373436,"conversation":"03309be9-8ebe-4e76-963e-caf3f65d40ac","agent":"claude","model":"the-model-that-answered","review":false,"duration_ms":41250,"ended":"answered"}
```

| Field | What it holds |
| --- | --- |
| `id` | An id for the line. |
| `ts` | When the AI was asked, in milliseconds since 1970. |
| `conversation` | The conversation's id (not its title). |
| `agent` | The AI's id in the council. |
| `model` | The model that answered when the AI's tool names one, else the one chosen in its council box, else absent. Masked like the other logs and cut to 80 characters. |
| `review` | `true` for a read-only review of a local AI's proposal. |
| `duration_ms` | Milliseconds from the request going out to the reply or the failure. |
| `ended` | `answered`, `stopped` (by the person), `out_of_usage` (a plan's allowance or a rate limit), or `error`. |

No prompt, no reply and no error text is written. A local AI's turn is not written here: the
local work log already times it.

- **On unless you turn it off**: the switch is **Time cloud AIs' turns for the scorecard** in the
  scorecard window. Off, nothing is written; lines already kept stay until cleared.
- **Size**: past 4 MiB the file is set aside as `cloud-turns.1.jsonl` (replacing the one set
  aside before) and a new one is started, so the two together stay under about 8 MiB, some forty
  thousand turns.
- **Clear the timing log** in the scorecard window deletes both files after asking.
- **It stays on this computer**: it is never sent to an AI, never synced to a linked computer and
  not part of any export. Only the engine writes it, and only the scorecard reads it.

## Limits

| What | Limit |
| --- | --- |
| Conversations opened for one scorecard | Those with a message since the window began, the 200 most recently used |
| Read of one conversation's log | Its last 8 MiB |
| Times and speeds kept for one AI | The newest 2,000 |
| Timing log | 4 MiB, and one set-aside file of the same size |
| Share or typical value | From 5 samples |
| Slow end | From 10 samples |

A conversation not touched since the window began is not opened. A line older than the window is
skipped by its time without being parsed. What was counted from a log is remembered until that
log changes, in the cache the rest of the app uses for files (which always re-reads a file
changed in the last three seconds). When a cap left something out, the window says how many
conversations were left out or shortened. **Copy summary** includes both counts when
applicable. These limits apply to the scan before project and task filters are applied.

## Checking the panel

With the project dependencies, Playwright and its WebKit browser installed, run
`node scripts/check-scorecard-browser.mjs`. The test renders the React panel with a simulated
desktop service and an in-memory clipboard. It covers slow, failed and out-of-order reads,
a retry and a timing preference saved across a project change. The installed app and live
conversation history need a separate trial.

## What was verified

Run on Linux when this was written. Nothing here was run in the installed app or against real
conversations.

- **Counting, from records written by the app's own code** (`scorecard.rs` tests): answers,
  passes, hidden replies, failed turns and imported copies written through the store; command
  results written by the command runner's report for success, an error code, the time limit and
  a signal, an edited command, a denial and a report with no status; MCP results in the words the
  MCP tests hold its report to; a cloud review's completed denial; board notes produced by the
  task board itself for take, done, block, hand and reopen; a deleted command report no longer
  counted; and that the result sent to the window holds none of the words of any message.
- **Windows, projects and caps**: only lines inside the window are counted; a conversation last
  touched before it is not opened; a project's counts hold its conversations and no other; the
  folder new conversations start with stands in for a missing one; the 200-conversation and
  8 MiB caps are reported when they cut something.
- **The board across conversations**: a task finished in one conversation and reopened in another
  is counted once, for the AI that finished it.
- **The cache**: an unchanged log is not read again for the same or a shorter window, is read
  again for a longer one, and is read again after a new message.
- **The timing log, through the real request path** (`engine.rs`): a cloud AI on a chat API
  answered by a scripted server leaves one line with no word of the request, the reply or the
  key; a failing server leaves `error`; a turn stopped by the person leaves `stopped`; a review
  is marked; a local model's turn adds nothing; the switch stops and restarts it. The CLI AIs go
  through the same lines of the engine but were not run.
- **The arithmetic and the wording** (`tests/scorecard.test.mjs`): medians, the slow end, the
  minimums, each cell, the suggestion for a clear lead, a gap that could be chance, a tie, a
  single AI and too few tasks, and the copied summary word for word.
- **The window**, in the demo with invented counts, in a browser: the three windows, both
  scopes, a council with local AIs, the switch, Clear with its question, Copy summary and Escape.
- **Cost of building it**, on an optimized build with `the_cost_on_a_large_sample`
  (`cargo test --release --lib scorecard::tests::the_cost_on_a_large_sample -- --ignored
  --nocapture`): 150 conversations of 2,400 events each over 60 days (half of each inside a
  30-day window) and both logs at their caps, 289 MB on disk in all: 562 ms the first time, and
  64 ms when opened again with nothing changed. The token report over the same sample took
  446 ms.
