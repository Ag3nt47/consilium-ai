# Installed Linux desktop trial with local models

The published **0.6.22** Linux desktop opened both chat messages found by paraphrase.
The project search also found a file by meaning. A separate chat request reached a
local model with an identifying code from that file. No provider account, phone,
linked computer or personal project took part.

## What ran

- Debian 13 x86-64, WebKitGTK 4.1, GTK 3, authenticated Xvfb and xdotool. The app
  opened its own 1240 × 820 Tauri window. No browser demo, injected frontend calls or
  substitute desktop backend took part.
- [Published DEB](https://github.com/Ag3nt47/consilium-ai/releases/download/v0.6.22/Consilium-Linux-amd64.deb),
  SHA-256 `65c85a3aceb12ce8c107fc75acc80da505465ad07e70f46b7d419cb37d822a50`.
  The checksum matched the [installer workflow](../.github/workflows/installed-skills.yml).
  A private `dpkg --root` installation used file ownership overrides for the unprivileged
  account. The isolated package database omitted dependency registration. The executable
  resolved both libraries from the host. `dpkg-query` reported `install ok installed`,
  `consilium --version` reported `0.6.22` and the installed executable SHA-256 was
  `4700e2a2b81e2bff6c156e653b76bec48d8a85510e08929818ec661e49629e98`.
- CPU only, Node 24.24.0 and node-llama-cpp 3.22.5 with its Linux x64 binary.
  [BGE small English v1.5 Q8_0](MENTOR_EMBEDDING_TRIAL.md) produced 384-dimensional
  embeddings. [Qwen2.5-Coder 0.5B Instruct Q4_K_M](HANDOFF_TRIAL.md) received the chat
  request. The [trial server](../scripts/desktop-model-trial.mjs) checks both model
  digests and provides the HTTP interface on loopback. It neither downloads the models
  nor supplies any canned replies. The runtime warned about token handling for both
  models and a tokenizer round-trip mismatch for BGE.

## Observations in the installed window

Four synthetic human messages were saved through the installed CLI. The sidebar search
showed incomplete coverage during the initial scan. After indexing, both searches had
zero word matches. Each showed four results in **Similar in meaning**.

| Query | First result | What happened on Enter |
|---|---|---|
| `why was I billed twice` | Why does my invoice show the same charge twice? | Opened Payments at the invoice question |
| `trek in the hills` | At dawn the hiker packed a tent, maps and shoes for the mountain expedition. | Opened Desktop acceptance at the hiking message |

The app reported three files and three passages after **Prepare local index**. After
adding a fourth file, the next search saw all four. The phrase `billed twice` found
nothing before the project vectors were ready. Repeating it after the embedding run
ranked `billing.md:1` first with **Similar in meaning**, showed the line and its case
code, and listed `refunds.md:1` second. Both native indexes were 2,164 bytes at this
point. The project and conversation results came from separate indexes.

With the project search panel closed, the only human message in **Local retrieval**
was `Summarize invoice disputes and reimbursement request.` The assistant had read
access to the disposable project. The server received 1,612 input tokens and reported
`streaming: true` and `hasPassage: true`. The latter checks for `CEDAR-417`, which
occurs only in `billing.md`. We did not use **Put in the message**. Only
`refunds.md` met the multiword threshold for automatic word retrieval. The
[passage selector](../src-tauri/src/library.rs) also looks up nearby vectors.

The project request establishes delivery of retrieved context. It did not yield a
usable summary. The model hit the 128-token cap, the app classified the response as
empty and the first trial server refused the immediate retry with HTTP 429 while
releasing its context. The server now queues that retry. No cloud quota was involved.

These short English examples check the installed flow. Results farther down the
list included unrelated material. Search quality on other inputs, automatic indexing
of binary documents, other operating systems and linked computers were outside this
trial. The first question can still arrive before the index is ready.

## Repeat in a disposable Linux desktop session

Use an installed copy of the same release and a clean user account with no connected
providers. Set `APP` to the executable, `RUNTIME` to the directory containing the
installed `node_modules`, and `BGE` and `QWEN` to the GGUF files in the linked
model reports. From the repository root start the service and keep it running.

```sh
node scripts/desktop-model-trial.mjs "$RUNTIME" "$BGE" "$QWEN"
```

In another terminal on that machine, use the printed loopback port for `PORT`.
Run the following in a fresh shell with no other profile selected. Keep the test
project outside any other project. Leave automatic approvals off and use only
the synthetic messages below.

```sh
set -eu
umask 077
trial="$(mktemp -d)"
export CONSILIUM_DATA="$trial/profile"
export CONSILIUM_SKILLS_DIR="$CONSILIUM_DATA/skills"
mkdir "$CONSILIUM_DATA" "$trial/project"
printf '%s\n' '{"auto_install_updates":false,"auto_update_agent_clis":false,"members":[]}' >"$CONSILIUM_DATA/council.json"
"$APP" new "Desktop acceptance"
"$APP" say "At dawn the hiker packed a tent, maps and shoes for the mountain expedition."
"$APP" say "Repaint the home screen navigation bar in blue."
"$APP" new "Payments"
"$APP" say "Why does my invoice show the same charge twice?"
"$APP" new "Recipe notebook"
"$APP" say "Use a teaspoon of cinnamon when baking an apple tart."
"$APP" new "Local retrieval" --folder "$trial/project"
echo "For duplicated invoice charges, open case CEDAR-417 with the accounts office." >"$trial/project/billing.md"
echo "At sunrise, walk the rocky mountain path with trail shoes and a map." >"$trial/project/hike.md"
echo "Use a teaspoon of cinnamon when baking an apple tart." >"$trial/project/dessert.md"
cat >"$CONSILIUM_DATA/council.json" <<EOF
{"members":["qwen"],"local_joined":["qwen"],"auto_install_updates":false,
 "auto_update_agent_clis":false,"auto_run_commands":false,"live_replies":true,
 "meaning_search":true,"meaning_server":"http://127.0.0.1:$PORT",
 "meaning_model":"bge-small-en-v1.5","access":{"qwen":"read"},
 "auto_local_backup":false,"auto_continue":false}
EOF
cat >"$CONSILIUM_DATA/custom-ais.json" <<EOF
[{"id":"qwen","name":"Qwen","local":true,"base_url":"http://127.0.0.1:$PORT/v1",
  "model":"qwen2.5-coder-0.5b-instruct"}]
EOF
echo '{"library":true,"library_passages":true}' >"$CONSILIUM_DATA/features.json"
"$APP" &
```

1. Wait for the initial scan. Open **Search** or press Ctrl+Shift+F for each
   query in the table. Check both the order and the conversation that Enter opens.
2. Turn on Qwen from its own card, open **Local retrieval** and select **Search
   project files** from Ctrl+K. Press **Prepare local index** and check the counts.
3. In the same shell create a fourth file.

   ```sh
   echo "For invoice disputes file a separate reimbursement request with the billing desk." >"$trial/project/refunds.md"
   ```

4. Search for `billed twice`. Check the result after the panel reports four learned
   passages. The background indexer polls every 30 seconds. Check the file, line,
   case code and method against the observations above.
5. Before sending a message, check both index files with the app's Rust parser.
   This verifies distinct owners, four complete records in each file, no skipped
   embeddings, the embedding dimension and an identical byte round trip.

   ```sh
   rustc --edition=2021 scripts/check-installed-indexes.rs -o "$trial/check-indexes"
   "$trial/check-indexes" "$CONSILIUM_DATA"
   ```

6. Close the panel, type the exact summary request above and send it to Qwen.
   Check that the service saw the marker without it being in the user message.

## Recorded checks

These are the SHA-256 values of the two index snapshots captured before the
chat reply. New runs generate different message IDs and paths. Compare the
content checks above instead of expecting identical hashes.

| File | SHA-256 |
|---|---|
| `meaning-index/index.bin` | `6d316e67861ecc68de7a1130599d899cad60a979c1254bda14ff8c828a3027d0` |
| `library-index/vectors.bin` | `1a90f17a909fa86f28e4b27f39bc7c0ca3557d17d4dbeb4e9d40b4d3bb58c44c` |

Both copies passed the Rust reader. Removing the last byte of a disposable
project index made the check fail. Substituting the conversation index for
the project index also failed. The [Aurelia provider check](AURELIA_APPOINTMENTS.md)
on this installation used synthetic records and did not launch the Aurelia HUD.
