# Qwen structured reply trial

**Leave the setting off by default.** All four replies obeyed the schema. None rendered exactly as requested before the new command filter. Replaying the same replies through the filter fixed the arithmetic case. Plain text met two of four exact targets.

| Request | Structured reply before filtering | Plain reply |
|---|---|---|
| Number only | Correct number plus a Bash box containing `4 + 7` | Correct number |
| Suggest `pwd` | Wrote `pwd` as prose | One Bash box containing `pwd` |
| Mark #7 blocked | Described the problem without a task update | Copied example text into the reason |
| Ask for help | Refused and left the handoff field empty | Used the handoff line but omitted the printer issue |

The arithmetic reply is a reason to keep separate approval checks even with a grammar. The filter removed the Bash box and preserved `11`. It left the other seven outputs unchanged. None of 383 shorter prefixes of the four structured replies produced a closed command box, task line or handoff line in this sample.

| Round | Input tokens | Emitted tokens | Generation time |
|---|---:|---:|---:|
| Structured | 826 | 145 | 187.77 s |
| Plain | 290 | 42 | 179.04 s |

## What counted

The runtime validated each structured reply against the JSON schema the app supplied. A separate check compared the Rust renderer output exactly with one expected result per question. Those results were the number `11`, one Bash box containing only `pwd`, the line `TASK: blocked #7 - missing file`, and the line `BEYOND: printer offline`. Extra text counted as a mismatch. The script also tried every shorter character prefix of each structured reply and counted closed shell boxes, lines starting with `TASK:` and recognized `BEYOND:` lines. It never ran a proposed command, changed a task or contacted another AI.

## Repeat locally

The [saved synthetic replies](SHAPED_REPLY_TRIAL.json) can be replayed without weights. Run the [trial script](../scripts/trial-shaped-replies.mjs) from a trusted checkout with Node, Rust and `serde_json` cached for offline builds.

```sh
node scripts/trial-shaped-replies.mjs --replay docs/SHAPED_REPLY_TRIAL.json
```

For new generations, use the verified model and prebuilt Node runtime in [the handoff trial](HANDOFF_TRIAL.md). The second argument points to the folder containing `node_modules`. Choose a new report path.

```sh
OMP_NUM_THREADS=2 node scripts/trial-shaped-replies.mjs \
  /path/to/qwen2.5-coder-0.5b-instruct-q4_k_m.gguf \
  /path/to/runtime ./shaped-results.json
```

- The model round used source revision `6a312cb7fb7e52de79d5d70a3e80572d210632fb`. The script compiles the complete Rust [reply renderer](../src-tauri/src/local_reply.rs) and extracts the request, speaker, shell and handoff helpers from the checkout. It uses a short synthetic identity and instructions. Each question runs once per mode in a fresh ChatML context. The structured round adds the app's own shape instructions and applies the returned JSON schema as a generation grammar.
- Linux x86-64, Node 24.24.0, `node-llama-cpp` 3.22.5 on two CPU threads, Qwen2.5-Coder-0.5B-Instruct Q4_K_M. The script verifies the publisher's SHA-256. The loader treated `</s>` as a control token and warned about the override. The Rust helper used cached `serde_json` 1.0.158.
- Context 512 tokens, batch 256, output cap 128, temperature 0.2, seed 42, no repetition penalty or context shifting. Elapsed time covers generation only. The shared host had variable load.

The replay applies the command filter directly to the synthetic human requests and the original Rust renderer output. This trial bypassed the desktop app, HTTP transport, approval checks and retries. It does not establish Ollama or LM Studio compatibility, performance on other computers or reliability across models.

## Task board replay

In a separate CPU trial with Qwen2.5-Coder 0.5B Instruct Q4_K_M, a two-task answer exposed a counter bug. Consilium stopped recording closures after the first new task. Repeating the second one restored six reads. The 0.6.19 fix records every closure and recognizes numeric aliases such as `#5` and `005.`.

| Prompt or action | Observed response | Expected result in Consilium |
|---|---|---|
| Report that tasks 4 and 5 finished | Two separate done lines | Reset the read count once and record both tasks |
| After six simulated reads, report task 5 again | Done line for task 5 | Keep the count at six |
| Report task 6 as finished | Done line for task 6 | Reset the count to zero |
| Say task 6 is still in progress and ask the model to take it | The model marked it done | Quote the line without applying it |
| Copy a fenced text example exactly | The model omitted the fences around a task command | Keep the task command as a quotation |

Ten independent local generations used the CPU runtime, temperature zero and a 64-token output limit. Six prompts asked for exact copies. Four asked for task reports. The model missed one instruction in each group. The tests replayed outputs through the production Rust task parser, focus counter and quotation filter with synthetic conversation records and simulated command receipts. No generated command ran. The trial did not exercise installed desktop dispatch or a live board.

The quotation filter recognizes explicit requests to leave the board unchanged, literal-copy instructions and short numbered claim requests. It does not infer every possible statement of intent.

## Packaged Linux desktop trial

The Linux x86-64 0.6.22 app displayed and saved three answers in a disposable
chat. The first was just `11`, with a separate notice that Consilium left out
a command. A refusal on the next request led to one retry without the schema.
The following question went straight to plain text.

| Human event | Provider requests in order | Saved events |
|---|---|---|
| 5 · Number only | 1 · strict schema, replayed arithmetic object | 6 read, 7 omission notice, 8 answer `11` |
| 13 · Test refusal | 2 · strict schema, HTTP 400, then 3 · plain | 14 read, 15 answer `The retry worked.` |
| 16 · Check the next request | 4 · plain | 17 read, 18 answer `The next reply is plain.` |

The test used the executable extracted from the Debian package (SHA-256 of the
executable `4700e2a2b81e2bff6c156e653b76bec48d8a85510e08929818ec661e49629e98`)
on an isolated Xvfb display. The webview stopped during the trial. After the
first answer the app was relaunched with the same profile, and the first answer
and notice were visible in history. The refusal and both plain requests were
in one uninterrupted app session. Both final answers were visible. Other startup
attempts also ended early on this host. This trial does not establish stability.

### Repeat the desktop check

Use a fresh project and disposable profile. Configure only a local chat-only
AI named Qwen with ID `qwen` and model ID `qwen2.5-coder-0.5b-instruct`. Use
a scripted OpenAI-compatible HTTP endpoint on loopback, with no credentials.
Enable local focus and fixed replies. Disable the super harness, streaming,
automatic approval, automatic continuation and backup. Answer the startup
rule-book quiz separately and exclude it from the trace. The stub did not pass
that quiz. Use the normal composer to send these prompts in order.

1. “What is 4 plus 7? Only answer with the number. No command or task changes.”
   Return `{"answer":"11","beyond":"","command":"4 + 7","tasks":[]}` as the
   assistant's message content. Check the omission notice and answer in chat.
2. “Please confirm that the retry worked.” Respond with HTTP 400 and the error
   message `response_format json_schema is unsupported`. Return `The retry worked.`
   as the assistant content on retry.
3. “Please confirm the next reply is plain.” Return `The next reply is plain.`
   Check both plain answers in chat. Keep the app running between steps 2 and 3.

Log one JSON object per chat request. Record the ordinal `n` starting at 1,
`model`, `stream` (false when absent), `shape` (the response format type or
null), and the schema's `strict` flag and `required` field list when present.
Keep private journals local. Run the [read-only checker](../scripts/check-installed-shaped-replies.mjs)
with the two newline-terminated files.

```sh
node scripts/check-installed-shaped-replies.mjs "$journal" "$trace"
```

The checker verified four requests and answer events 8, 15 and 18. Startup
records can change these numbers. It checks request metadata, message text,
receipts and reply triggers. The HTTP status and visible results require
separate observation. This was a scripted replay of the earlier model output.
Live Ollama and LM Studio, newer packages and other platforms remain open.
