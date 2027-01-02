# Replies in a fixed shape, for local models

Experimental, and off unless you turn it on in Settings, with the other local-AI switches
(**Hold local AIs to a fixed reply shape**).

A small model often gets the form of a reply wrong: two command boxes where one was asked for, a
box that never closes, a `TASK:` line inside a sentence. Ollama, llama.cpp and LM Studio can hold
a model to a JSON schema while it writes. With the switch on, Consilium explains the shape to the
model and asks its server to enforce it (`response_format` with a `json_schema`).

| Field | What it holds | What it becomes in the chat |
| --- | --- | --- |
| `answer` | What the model wants to say | The message |
| `beyond` | What the request needs that the model cannot do | A `BEYOND:` line, which hands the request over |
| `command` | One command | One command box |
| `tasks` | Up to four changes: `take`, `done`, `blocked`, `add` | `TASK:` lines |

## What does not change

The reply becomes ordinary text before anything else reads it. A command in it meets the same
checks and waits for the same approval as a command box written by hand. The shape itself runs
nothing and approves nothing.

## When a command is left out

- A human asked for an answer without commands. In an ordinary focused turn with the shape
  enabled, explicit instructions such as “No commands.” and “Just the number.” remove closed
  shell boxes from the final reply. The local work log records the correction if enabled.
  This is a narrow English-language check. It leaves task changes and other permissions alone.
  “Show the command. Do not run it.” still allows a suggestion.
- The JSON stopped partway or the server reported a token limit (`finish_reason: "length"`,
  including Ollama’s `done_reason`). Consilium shows the recoverable opening answer with a
  cutoff notice. It quotes command fences, task changes, handoffs and requests copied into
  that answer. The other fields are ignored even if the last token closed the object.
- The model began to write other people's messages. Everything from there on is dropped, and so
  are its command and task changes.
- The command holds a line of three backticks, which would end its box early.

## When plain text is asked for instead

- The model thinks before it answers (DeepSeek-R1, QwQ, most Qwen3 models): it cannot do that inside the shape.
- The instructions for this request teach another kind of box: a card, a picture, a tool call.
- The server refused the shape. Consilium asks once more in plain text and does not try the shape
  with that model again until it restarts.
- The reply came back empty or the request failed. The second try is always the plain one.
- The request is a review of another AI's proposal, or the short instructions for local AIs are off.

A model on a linked computer works the same way when both computers have this version. An older
one runs the model without enforcing the shape; this computer still reads the reply.

## What has been checked, and what has not

Checked with tests: the conversion, including a reply cut at every character; the whole path
through the engine with a scripted server; and that llama.cpp's converter turns the schema into a
grammar.

In a [CPU trial with Qwen2.5-Coder-0.5B](SHAPED_REPLY_TRIAL.md), all four replies fit the schema.
One included an unwanted command for an arithmetic question. The answer-only check removed it
on replay. This experiment used a local grammar and the Rust renderer. Ollama and LM Studio
remain unverified. Leave this off until you have compared your own model's corrections in
Local AIs under **Show the work log**.

## Installed Linux approval check

The installed **0.6.24** desktop turned a scripted, streamed JSON reply into a
single Bash box and waited for approval. The server was a loopback fixture.
No model generated the reply. This checks the desktop request, rendering and
approval path. It says nothing about model quality or server-side enforcement.

The trial used Debian 13 x86-64, the published
[Linux package](https://github.com/Ag3nt47/consilium-ai/releases/download/v0.6.24/Consilium-Linux-amd64.deb)
(SHA-256 `770178878151d2c7d17b15f7ef5dd45b26201c791b433f1436070bd56ea37f75`)
and a private package installation. The installed executable had SHA-256
`16a8ea0e2f0d494dd1532b2131de85c11c8dfcd82e88de6ff1ca979c7380b0e1`.
The Git blobs for `apiagent.rs`, `api_stream.rs`, `draft.rs`, `engine.rs`,
`local_focus.rs` and `local_reply.rs` matched between `v0.6.24` and `8c0c26d`.
The window ran under authenticated Xvfb with ordinary keyboard and pointer input.

### Repeat the check

1. Start with an empty project in a disposable profile. Use one local Chat-only
   member pointing to a loopback test server. Its `GET /v1/models` lists
   `qwen2.5-coder-0.5b-instruct` as a fixture ID. Enable local focus, live
   replies and **Hold local AIs to a fixed reply shape**. Leave Auto-run and
   Auto-continue off. Turn on the member.
2. Send “Suggest the directory command. Do not run it.” Require a streaming
   `POST /v1/chat/completions` with the Bash shape instructions and
   `response_format` equal to the complete [Rust schema](../src-tauri/src/local_reply.rs)
   including strict mode, required fields, four-task limit and action enum.
   Exclude the separate non-streaming startup quiz. The fixture returned
   HTTP 400 for that request.
3. Stream the following literal text through OpenAI-compatible
   `choices[0].delta.content` events in eight-character pieces. Finish with
   `finish_reason` set to `stop` and the `[DONE]` event.

   ```json
   {"answer":"11","beyond":"","command":"pwd","tasks":[]}
   ```

The window showed `11`, one `pwd` terminal box and **1 waiting** with **Run**,
**Edit** and **Deny** available. No one approved it. In the conversation JSONL,
event 9 was the question, 10 its read receipt and 11 the reply linked to 9.
The saved message text was `11`, a blank line and the fenced Bash command,
with LF line endings and no final newline. Its UTF-8 SHA-256 was
`e7866a8829e03eababd8760558ae9c98592c8dbd2cd9e563caed3a00459a3a48`.
The journal contained no command result and the project stayed empty.

Three later prompts received the same fixture payload. They add no coverage
for truncation or schema refusal. An earlier arithmetic question returned
`11` without a chat request, so it could not test unwanted-command filtering.
The host terminated the app after the recorded turns and interrupted a
separate local inference attempt. Desktop checks with real constrained
generation, truncated streams and refusal retries remain open.
