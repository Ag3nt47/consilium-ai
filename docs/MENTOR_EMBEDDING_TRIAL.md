# Local mentor lesson retrieval

Two CPU embedding models processed the same 13 synthetic messages. The existing
Rust index quantised the vectors and ranked up to three saved lesson contexts
by cosine similarity. A match requires a score of at least 0.80 and a lead of
at least 0.04. The scores below show the raw ranking, before the prompt filter.

| Message compared with the earlier situation | MiniLM L6 v2 | BGE small English v1.5 |
| --- | --- | --- |
| Rephrased password reset request | 0.9420 selected | 0.9084 selected |
| Mountain hike → trek in the hills | 0.5912 skipped | 0.8229 selected |
| Duplicate charge → billed twice | 0.6713 skipped | 0.8227 selected |
| Rephrased failure about an expired link | 0.9042 selected | 0.9653 selected |
| Two similar reset lessons | 0.9420 vs 0.9781 skipped | 0.9084 vs 0.9345 skipped |
| Opposite instruction, “Do not send…” | 0.8915 selected | 0.8088 selected |

Both models retrieved the exact request. Neither selected a lesson for an
unrelated request, an exact tie, a removed lesson or a deleted source failure.
The last row exposes a limitation. Both models ranked a forbidden action's
topic highly. Topic overlap cannot establish intent.

**Neither prompt included the lesson for “Do not send a password reset email
to the user.”** After adding the filter, both sets of saved vectors were replayed
through the prompt path. Each still suggested the reviewed lesson for the
positive request. A separate word-match test confirmed the same behavior.

The prompt filter withholds mentor suggestions for that turn when the latest
direct request contains a recognised English prohibition at a clause boundary.
It recognises “do not”, “don't”, “never” and “must not”, including some forms
with “please” or a member name. A command result cannot replace that request.
“Don't forget to send” and “don't hesitate to send” remain eligible.

This narrow check can miss indirect phrasing and other languages. It can also
withhold unrelated suggestions in a mixed request or misread quoted instructions.
It changes no saved lesson, action permissions or ranking thresholds.

In a separate harness with simulated storage and service state, the real
`keep` and `for_prompt` functions used the password request pair from each
model. The prompt included the person's note and check name. An unreviewed
answer, a nonlocal or reviewing turn, paused or stale indexing, and deleting
the source conversation all suppressed the semantic match.

These observations cover a small English fixture. Both GGUFs triggered runtime
warnings about the end token and a tokenizer round trip. All 26 vectors had
384 finite dimensions and a nonzero norm. The trial used an isolated Rust
harness with the repository's index and ranking source. It did not exercise
the desktop app, an embedding server, or a mentor AI answering a real report.

## Reproduce the ranking

Use Node 24, a directory with an existing CPU installation of `node-llama-cpp`
3.22.5 and its native binary, and one of these GGUFs. The script checks its
SHA-256 before loading and never installs a runtime or downloads a model.

- [MiniLM](https://huggingface.co/second-state/All-MiniLM-L6-v2-Embedding-GGUF/tree/544f204f2eaa2d71361ffc74d6df7170285b286a) — `all-MiniLM-L6-v2-Q8_0.gguf`
- [BGE](https://huggingface.co/CompendiumLabs/bge-small-en-v1.5-gguf/tree/d32f8c040ea3b516330eeb75b72bcc2d3a780ab7) — `bge-small-en-v1.5-q8_0.gguf`

From the repository root, with the Rust app's dependencies available offline,
set `MODEL` to the local file and `RUNTIME` to the directory containing
`node_modules`. Use a new output path for each run.

```sh
export CONSILIUM_MENTOR_TRIAL="$(mktemp -d)/mentor.json"
node scripts/check-mentor-embeddings.mjs "$MODEL" "$RUNTIME" "$CONSILIUM_MENTOR_TRIAL"
cargo test --offline --manifest-path src-tauri/Cargo.toml --lib local_embedding_trial -- --ignored --nocapture
cargo test --offline --manifest-path src-tauri/Cargo.toml --lib direct_prohibitions_suppress_mentor_suggestions
```

The ignored test asserts the controls and prints the model-dependent decisions.
A passing test does not require perfect recall or correct handling of negation.
The fixture contains only synthetic text and its vectors.
