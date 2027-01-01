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

## Installed Linux trial, January 1, 2027

Codex observed three increasingly long **Qwen writing…** drafts in the real
Consilium 0.6.22 window. The app saved one finished reply. Qwen echoed the
question verbatim, so the model failed to answer it. This trial checks delivery
and persistence. Earlier scripted tests covered all three systems. Real cloud
providers and installed macOS and Windows sessions were outside this trial.

The desktop ran the packaged Linux x86-64 executable in an isolated directory.
Its SHA-256 matched the [installed DEB trial](INSTALLED_MODEL_TRIAL.md)
(`4700e2a2b81e2bff6c156e653b76bec48d8a85510e08929818ec661e49629e98`).
The stream reader, draft code, engine, chat client and React draft view were
unchanged between `61d59c6` and `ff92cd6`. A private Xvfb display ran the
WebKitGTK window. The test used the normal chat controls without injecting
frontend calls or substituting a desktop backend.

The only council member was local Qwen2.5-Coder 0.5B Instruct Q4_K_M with
Chat access. The [trial service](../scripts/desktop-model-trial.mjs) ran real
CPU inference. A loopback relay forwarded the request and each server event
unchanged, pausing after chunks 4, 10 and 17 to capture the window. These pauses
rule out using this trial to measure latency. The service accepts streaming
chat requests only. It returned HTTP 400 for the separate non-streaming
rule-book quiz at startup. The chat request succeeded over HTTP 200.

| Chunks delivered | End of visible text in the Qwen draft | Saved events |
|---|---|---|
| 4 | In two | 6 |
| 10 | In two plain English sentences, explain why | 6 |
| 17 | …leaves look green in sunlight. No | 6 |
| 19 and end of generation | Ordinary Qwen message, no writing indicator | 7 |

The conversation file had the same SHA-256 before and after all three draft
captures (`44140c5b0d9237e52e2a7d449575f0935903939e482968d5a9fce310a45b211d`).
Event 5 was the human question, 6 its read receipt and 7 the only model
message, linked to 5. The saved 95 characters matched the assembled stream and
the model's own output hash
(`cd9b87501e1da4a7b42098c4eea8bb5c26fedd2027863b1bf34457a90484f3d1`).
The app and service agreed on 2,112 input tokens and 19 output tokens.

In a separate turn the user asked for a story about a red kite and a blue
moon. After the relay forwarded four chunks, clicking **Stop** aborted the
stream. The window returned to idle. The original seven events stayed intact.
Only the new question, its receipt and a system note saying “Stopped Qwen.”
were appended. The pending turn was gone. This stop occurred before the
capture showed any draft words for the second request.

### Repeat the check

1. Use a disposable profile and the [local model setup](INSTALLED_MODEL_TRIAL.md).
   Start one new conversation with an empty project. Leave the library and
   meaning search off. Give Qwen Chat access and leave automatic approvals off.
   Keep **Show answers while they are being written** on, then turn Qwen on.
2. Send only “In two plain English sentences, explain why leaves look green in
   sunlight. No code or headings.” to Qwen. While **writing…** is visible,
   read two distinct, growing prefixes from the draft itself. At each observation
   run `sha256sum` on this conversation's JSONL file. Require identical hashes.
3. Wait for a single final message to replace the draft. Before sending anything
   else, run the following from the repository root. Use the file from your run,
   the common draft-time digest, the service's `answerSha256` and two visible
   prefixes. Keep the journal and screenshots private. Each conversation has
   different identifiers.

   ```sh
   node scripts/check-live-reply.mjs "$journal" "$during" "$answer" "$first" "$second"
   ```

The read-only checker verifies the saved events and exact text for this
single-turn plain-text experiment. It requires observations from the window
and cannot establish what appeared on screen by inspecting a log alone.
