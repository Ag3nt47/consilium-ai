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
