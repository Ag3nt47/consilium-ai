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

Local AIs have had a smaller history of their own all along and are not affected.

`src-tauri/src/prompt.rs` (`stepped_start`) draws the line and `src-tauri/src/recall.rs` finds
older messages.
