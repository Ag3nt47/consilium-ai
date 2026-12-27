# Long conversations

Each request to a cloud AI carries the conversation so far. In a long one that is most of what is
sent. With **Send long conversations to cloud AIs in a shorter form** (Settings → Council and
automation; on unless you turn it off), an AI gets:

- the newest messages in full: between about 20,000 and 40,000 bytes of them;
- everything it has not answered yet in full, up to the ordinary limit, even when that is more;
- your latest request in full, even when much has been written since;
- the older part as a digest of its decisions, requests and results.

**Nothing is out of reach.** When the digest is not enough, the AI replies `RECALL: <words>` and is
asked again at once with the older messages that hold them. You do not see that exchange, and the
tokens of both requests are counted together under **usage**. `RECALL:` finds words, not meanings,
and only in the same conversation.

The line between the two parts moves in steps, about every 20,000 bytes, and not with every
message. The start of a request then stays the same for many turns. Providers that reuse a start
they have just read charge less for it.

## Measured

On a made-up council conversation of 600 messages (answers, commands and their output), over the
requests of its second half:

| | Conversation in one request | Starts as the request before did |
|---|---|---|
| Whole (as before) | 79,704 bytes | 51 bytes |
| Shorter | 37,295 bytes | 28,538 bytes |

A conversation under about 40,000 bytes is sent whole either way. What a real provider charges, and
how often an AI needs to recall something, has not been measured.

Local AIs have a smaller history of their own; see below.

`src-tauri/src/prompt.rs` (`stepped_start`) draws the line and `src-tauri/src/recall.rs` finds
older messages.

## Local models

A local model has a small window, so a long conversation never fitted in full. Its oldest message
used to change with every request, and a program such as llama.cpp or Ollama reuses only what a
request has in common with the start of the last one, so it read nearly everything again at each
step. Older messages now leave in steps here too. What it has not answered yet stays in full as
long as it fits.

Measured on a made-up job of 40 commands in a long conversation, the part of the conversation that
differs from the request before went from 11,786 to 4,057 bytes with an 8,192-token window, and from
21,349 to 4,025 with 16,384 or more. Right after a step the model sees less of the older messages
in full than before. How much time this saves depends on the computer; it has not been timed with
a real model.
