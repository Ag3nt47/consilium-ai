# Search by meaning

Experimental, and off unless you turn it on in Settings, with the other local-AI switches
(**Search by meaning**).

Searching every conversation finds messages that hold your words. With this on, a second group,
**Similar in meaning**, also shows messages about the same thing in other words. The word matches
stay first and do not change. A result opens at its message like any other.

## What it needs

An embedding model on this computer: a small model that turns text into numbers and cannot chat.
Consilium does not download one and does not start its server.

| Program | What to do |
| --- | --- |
| Ollama | `ollama pull nomic-embed-text` (about 270 MB) |
| LM Studio | Download an embedding model and start the local server |
| llama.cpp | `llama-server -m <an embedding model>.gguf --embeddings` |

Settings then lists the models it finds. When a server does not say what a model can do, the
model is listed apart, and you can also type an address and a name. A model is used only after it
has answered a short test text.

## Where your text goes

- **To the model you chose, on this computer, and nowhere else.** The address must be 127.0.0.1,
  another 127.x address, ::1 or `localhost`; anything else is refused, also when it is written into
  the settings file by hand. No proxy is used and no redirect is followed. Models that Ollama only
  passes on to its cloud are refused.
- Keys and tokens are masked before the text is sent.
- With the switch off, or no model chosen, nothing is sent and no server is contacted.
- Consilium cannot see what the program at that address does with the text. A server you set up to
  share its work with another computer still does so.

## What is kept

`meaning-index/index.bin` in Consilium's data folder. For each piece of a message it holds the
model's numbers and three hashes: of the conversation, the message and the text. It holds no
words, but the numbers do say something about the text: someone with the file and the same model
could test whether you wrote about a subject. Treat it as you treat the conversations beside it.

It is never synced to a linked computer, put in an export or sent to an AI.

- A deleted message, or one in a deleted conversation, is no longer found from that moment, because
  every result is read from the conversation itself. Its numbers leave the file soon after, usually within a minute, also with
  the switch off. If Consilium is closed, they leave after the next start.
- A changed message is indexed again.
- Turning the switch off stops everything and keeps the index. **Delete the index** removes it and
  turns the switch off.

## How the index is made

In the background, newest messages first, up to eight pieces to a request. It stops, even in the
middle of a request, while a local AI answers in the app or for a linked computer. It waits while
less than a tenth of the memory is free, and rests after each batch for as long as the batch took,
up to five seconds. **Pause indexing** stops it until you continue or restart Consilium. After a restart it goes on from what
the file holds. New messages are picked up within about a minute.

## Limits

- What people and AIs wrote is indexed, as for word search, not Consilium's own notes and errors.
- A message is cut into pieces of up to 1,000 characters. Of a very long one, the first 32 pieces are
  indexed (at least 24,000 characters).
- If the model skips a piece of text, Settings and search results show how many messages are
  affected. Those messages count toward indexing progress even if the model skipped all their
  text. Other pieces can still match. Try a word search for text the model missed.
- The file may take 64 MiB: about 81,000 pieces from a model that gives 768 numbers. Past that the
  oldest messages are left out, and the search and Settings say so.
- The nearest messages are shown even when none is about your question; there is always a nearest
  one. No percentage is shown, because the number behind the order is not a chance of being right.
- A search has the model work, so the first one after a break waits for it to load. It is sent
  even while a local AI answers.
- A local AI running in the terminal version of Consilium is not noticed.
- Loading this model can make Ollama unload another one when memory is short.
- Changing the model makes the index again. So does another model put under the same name, noticed
  the next time there is something to index.
- A damaged file is not trusted: from the first damaged record on, everything is left out and
  indexed again.

## What was measured

The index code alone, on invented numbers (80,000 pieces of 768, a 65.6 MB file, just under the
cap), optimised, on a shared 4-core Linux machine. Your computer will differ.

| Step | Time |
| --- | --- |
| Search all pieces | 55 to 72 ms typical, 125 ms at worst (three runs of 20 searches) |
| Read the file back and check it | 69 to 87 ms |
| Leave out 8,125 deleted messages | 36 to 66 ms |

Keeping one byte for each number instead of four still finds 98.5% of the 20 exact nearest.
To repeat it, from the repository's folder:

```
rustc --edition 2021 -O --test src-tauri/src/meaning_index.rs -o meaning-index-test
./meaning-index-test --ignored --nocapture
```

Reading the conversations themselves, in a debug build on the same machine: 80,000 messages in 400
conversations (72 MB) took 3.1 seconds the first time and 0.1 seconds when nothing had changed
(`cargo test --lib -- --ignored --nocapture the_cost_of_a_look`, in `src-tauri`).

How long a model takes to index was not measured; that depends on the model and the computer.

## What was checked, and what was not

Checked with tests, against a scripted server: refused addresses, redirects and cloud models;
nothing sent with the switch off; wrong sizes, unusable replies and errors midway; a damaged or
cut file; deleted, changed and very long messages; the cap; giving way to a local AI; Pause,
Delete and a restart. The window was checked in a browser with sample data.

The [installed Linux trial](INSTALLED_MODEL_TRIAL.md) used BGE small English v1.5
to index four synthetic messages. Both paraphrases ranked the intended message first
and Enter opened its conversation. The [mentor retrieval trial](MENTOR_EMBEDDING_TRIAL.md)
also compared BGE with MiniLM and found limitations around negation. These checks do
not measure the benefit of model-specific opening words or performance on other
languages. Windows and macOS desktop results remain unmeasured.
