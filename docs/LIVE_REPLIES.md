# Live replies

While an AI is writing, Consilium shows what it has written so far at the end of the conversation,
marked **writing…**. When the answer is finished, the message takes its place. If it is going the
wrong way, **Stop** ends it early.

The switch is **Show answers while they are being written**, in Settings → Appearance. It is on
unless you turn it off. Off, every AI is asked exactly as it was before live replies existed.

## What each AI shows

| AI | What you see |
| --- | --- |
| Claude Code | The answer as it grows. An older version that does not know the option for this is asked without it, and shows each passage when it is finished. |
| Antigravity | The answer as it grows. |
| Chat-API AIs and local models | The answer as it grows, when the server can send it in pieces. A server that refuses is asked once more in the ordinary way, and not asked for pieces again until Consilium restarts. |
| Codex | Each passage when it is finished. |
| Gemini CLI | Nothing until the end: as Consilium runs it, it reports only the finished answer. |
| An AI on a linked computer | Nothing until the end. Drafts are not sent between computers. |

## What a draft is not

A draft is a picture of an answer, not the answer.

- **Nothing in it can be used.** It has no Run, Approve or Send button, and cards, tool calls and
  computer requests are shown as a line such as "Drawing a card…". All of them come with the
  finished message, under the same approvals as before.
- **It is not kept.** It is never written to the conversation, synced, exported, searched or shown
  to another AI. It goes when its message arrives, when the AI stops, and when the turn ends.
- **Hidden reasoning is left out**, whether a model sends it beside the answer or inside `<think>`.
- **Secrets are masked** by the same rules as in finished messages. The last word is held back until
  it is complete, because half a key does not look like a key yet.
- **An answer cut off partway is never taken for a short one.** If a server breaks off, the turn
  ends in an error, or the whole answer is asked for again.

The finished message can differ from the draft: Consilium may still send an answer back to be
corrected, as it always has.

## Where it is in the code

`draft.rs` decides what may be shown and how often, `api_stream.rs` reads answers that come in
pieces, `cli_draft.rs` reads the command-line AIs, `live_turns.rs` keeps the newest draft for a
window that was reloaded, and `src/LiveDrafts.tsx` draws it.

## Not yet tried

Tested with scripted servers and scripted command-line programs on Windows, macOS and Linux
(the command-line ones on macOS and Linux only), and in the browser demo. Not yet tried with a
real provider or a real local model in the installed app.
