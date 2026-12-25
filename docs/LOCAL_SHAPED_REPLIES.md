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

- The reply was cut off. What the model said is shown, with a note; no command and no task change
  is taken from it.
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

**Not checked: any real model.** Whether replies get better, worse or slower is not known, which
is why this is off. The work log (Local AIs, then **Show the work log**) counts how often each
model was corrected, so you can compare.
