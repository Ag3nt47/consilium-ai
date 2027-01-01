# Checks, mentors and lessons

## Check an HTML file after a build

Put the following two lines in `.consilium/checks.txt` if your build writes `site/index.html`. Change the first line to the build command you use. An explicit check list replaces the project's detected test commands, so include any other checks you still need.

```text
npm run build
page-check site/index.html
```

The second line runs the copy of `page-check` bundled with Consilium. It opens the page in a headless browser on this computer. It runs the page's scripts. Those scripts may request external resources, so use this only with a project you trust. The same chat permissions apply as for other checks.

Supply an unquoted, relative HTML filename with forward slashes. Spaces within a name are allowed. URLs, shell expressions, hidden folders, parent directories and linked paths are rejected. The file is checked after preceding build commands finish. The page must exist then. This form never opens an address copied from chat.

A passing run requires an exit code of zero and a final `RESULT: OK`. The tool reports page problems separately from a missing browser or failed browser process. Page checks run again even if the Git files have not changed, because build output or linked assets can change independently. They do not run in the previous-commit comparison folder.

## Check a local AI on demand

Open the member's council menu, select **Check local AI**, then **Run check**. The report covers its local server, installed model, memory and disk. An idle model that is on gets a short readiness question. This can load its weights. The check never sends the conversation, starts a server, posts an answer to chat or changes the power switches. If the model is busy, off or starting, the question is skipped. Closing the window discards the report.

## Check a cloud AI's work

A cloud AI changes files with its own tools. When its turn is over, Consilium runs the checks of the
project on them: its own reading of every changed file and of every new file Git does not know yet
(up to 200), then the types, lint and tests that the project has, or the commands in
`.consilium/checks.txt`. What the AI committed since your message is checked like the rest. A check
that failed before the change does not count.

A failure goes back to the AI that did the work, with only the lines that say what failed. You set
how often (0 to 5, twice at first) and, if you like, after how many tokens for one request it stops.
Then Consilium says that the check still fails.

- By itself this happens only in a chat with Auto-run on. A command that Auto-run would hold for you
  is never used as a check. In any other chat a button runs the checks once, after showing them.
- Where these checks run, "Hand faults straight back to the AI that made them" leaves that chat to them. They read the same
  files, and one fault goes back once.
- Work in an AI's own copy of the project is not checked here, because it is not in the folder yet.

## Help from a mentor

When a model on this computer fails the same check as often as you set (2 to 5 times, 3 at first),
Consilium writes a report of at most 800 characters: the check, the lines that say what failed, and
the first line of the last attempt. Secrets are masked and folders of this computer are shortened. A
card in the chat shows the report word for word and the AI it would go to. Without your yes nothing
leaves the conversation, and every report asks again.

The mentor gets that report and a fixed line about its task: no memory, project note, folder or
conversation. It is asked once, and if it cannot answer, no other AI is asked instead. A command-line
AI still reads its own settings, as it does whenever it starts. You read the answer in the panel. Then
you can give it to the model that is stuck, keep up to 400 characters as a lesson, or close it. A
model on this computer can see one reviewed lesson when its request or failure shares at least two
telling words with it.

If you leave **Help from a mentor** open, the lesson box fills in when the answer arrives.
You can edit or clear the draft. While the panel stays open, a refresh keeps your changes
with that report, even if another answer appears first. Only **Keep as a lesson** saves the
draft. Clearing the box disables that button.

Run `node scripts/check-mentor-lesson-ui.mjs` with Playwright and Chromium installed to
check this flow. Set `CHROMIUM_PATH` to use a local browser executable. The fixture delivers
a simulated answer through the panel's refresh signal and checks the 400-character limit,
drafts across refreshes and the exact text passed to the save command. It uses no live mentor account.

If you keep a lesson while **Search by meaning** is on with a model chosen, Consilium also saves
local fingerprints of the request and failed reply. When words find nothing, it can compare the
current request or failure with those behind the 40 most recent lessons. It uses only messages
already in the local search index. A close, unambiguous match can bring back the lesson even when
the wording differs. New messages often have no index entry yet. When the index is busy, paused,
off or unavailable, word matching still works.

This lookup makes no model request. It sends no lesson to the embedding model or mentor, and
never includes the earlier messages in the lesson. Lessons stay on this computer and can be
deleted one by one. Deleting a conversation removes its reports, check results and lesson links.
The reviewed lesson itself remains available by words.

## What replaced two unused files

`escalation.rs` (nothing called it) and `health.rs` (never compiled) are gone.

- The mentor above does what the first described, with a card for every report.
- The second looked for signs of a used-up plan, which `bench.rs` does. It also took a silent program
  that uses no processor time for a stuck one. That part was not kept: an AI that waits for its
  provider looks the same, so working answers would have been stopped.
