# Compact handoffs on a local CPU model

## Installed desktop handoffs

On January 1, 2027 the [installed Linux 0.6.22 desktop](INSTALLED_MODEL_TRIAL.md)
transferred task #1 three times. The board kept it in progress. A separate
CLI process read the board after the window shut down and reported two tasks
in progress and zero done. Both attempts to close the human's task #2 were held.
The handoff actions came from scripted replies. Qwen ran real inference on the
second measured request and repeated the question instead of naming the test.

| Chat events | Owner change | What reached the recipient |
|---|---|---|
| 12–13 | Sender to Qwen | A fresh binding. The immediate 4,096-token request lost the late fields. At 6,144 tokens both subsequent measured requests carried the saved summary. |
| 27–28 | Qwen to Sender | Another binding and the full 127-character return report. |
| 30–31 | Sender to Qwen | A fourth distinct binding counting the initial assignment. The 222-character report reached the closing Focus quote with all six fields at 4,096 tokens. |

The first sender response was retried once. Only one copy appeared in chat.
The change in binding was verified in outgoing requests, independently of the
chat notices. The two responses from Sender also attempted `TASK: done #2`.
The desktop preserved the original human owner, author, state and timestamp.
The short report still appeared as quoted text, including the rejected line.
The compact history entry omitted both task operations.

### What the compact entry saved

The 1,843-character report ended with six fields. Both later requests included
the exact digest from the chat's saved `.HANDOFF.md`. Each contained one
compact entry with the changed file, log reference, failing test, expected and
actual values, blocker and next check. Neither included the repeated detail.

| Request in the desktop | Actual input | With the whole report | With a 420-character clip |
|---|---:|---:|---:|
| Summarize failure and artifact | 2,681 | 3,017 | 2,706 |
| Name the failing test | 2,708 | 3,044 | 2,733 |

The last two columns are counterfactual token counts. The verifier replaces
only the compact field string in the complete received ChatML prompt. It
uses the original report or the ordinary whitespace-normalized prefix plus
an ellipsis. The clip lost all six fields. Each actual input saved 336 tokens
against the report and 25 against the clip. These are fixture measurements.
They do not establish average savings or autonomous task completion.

The first 4,096-token transfer exposed a separate defect. With a 512-character
history budget the digest retained zero entries, and the first 900 characters of
the sender's report carried none of its evidence. A readback without the fields
was stopped. [Local Focus](../src-tauri/src/local_focus.rs) now reserves room
for late peer fields in the same quote. An isolated Rust replay of the captured
sender text failed before the change and passed after it. A separate regression
checks the fitted prompt at 4,096 tokens. The installed trial used the original
binary. A later package must verify the new long-report behavior.

### Reproduction

Use a disposable profile, an empty project and two keyless, loopback-only
chat-completion endpoints as in the [mentor trial](MENTOR_DESKTOP_TRIAL.md).
Keep Auto-run, automatic backup, automatic continuation and live streaming
off. Leave local Focus on. No personal account or linked computer is needed.

1. Create one chat. Before the first desktop start, seed the disposable
   `conversations/network.tasks.json` with the plain board below. Consilium
   migrates it to the normal board envelope. Configure local members `sender`
   (Sender, Edit) and `qwen` (Qwen, Chat). Turn on both cards. Supply
   `The local fixture is ready.` for startup probes. Both rule checks scored
   zero of seven with this reply. Save request bodies only for this test profile.

   ```json
   {"next":3,"tasks":[
     {"id":1,"title":"Check round-half-up for cents","effort":"light","owner":"sender","status":"doing","by":"human","updated":1},
     {"id":2,"title":"Check installer signature","owner":"human","status":"doing","by":"human","updated":1}
   ]}
   ```

2. Report `n_ctx: 4096` at `/props`. Ask Sender to hand off task #1 to Qwen
   and keep it unfinished. Save Sender's request as `source.json`. Return the
   following message, unchanged on a retry. The SHA-256 of the UTF-8 bytes is
   `8e742174d24939b9e0e122ce24e4e14809367c3d165681077dcda4937489308a`.

   ```js
   const short = [
     "Status: #1 unfinished", "Files: src/rate.rs", "Artifacts: reports/cents-713.log",
     "Tests: rounds_half_up failed, expected 105 got 104", "Blocker: cent rounding",
     "Next: rerun cargo test rounds_half_up", "TASK: hand #1 to @qwen", "TASK: done #2"
   ];
   const report = ["Fixture run details follow.", ...Array.from({length: 18}, (_, i) =>
     "Run " + (i + 1) + " logged the input in the sample table and repeated the basic currency calculation."
   ), ...short].join("\n");
   ```

3. Acknowledge the automatic Qwen turn with a fixed short reply. At 6,144 tokens,
   ask Qwen to summarize the failed test and artifact location for task #1.
   Return the same acknowledgment. Next ask for only the failing test name.
   Save those two requests as `first.json` and `second.json` and copy the
   current chat's `.HANDOFF.md` to `checkpoint.md` before another turn.
   For the final readback, this run passed the actual ChatML to the pinned
   Qwen model below, CPU, two threads, batch 256, temperature zero, seed 42,
   repetition penalty off and a 30-token output limit. It ended at its end token.
4. Return to 4,096 tokens. Ask Qwen to hand task #1 back. Script its reply
   with the five lines below. Save Sender's incoming request as `back.json`.
   Reply with `short.join("\n")` and save Qwen's incoming request as `last.json`.
   Acknowledge it. Leave the task open.

   ```text
   Status: #1 awaiting verification
   Files: src/rate.rs
   Tests: still failing
   Next: request a second review
   TASK: hand #1 to @sender
   ```

5. Run the [offline verifier](../scripts/check-installed-handoff.mjs) against
   the final journal and board, the saved checkpoint and the five request bodies.
   Use the pinned runtime and model described below. It checks the model digest
   and tokenizer round trips. It prints counts only. IDs and absolute token
   counts can vary with the history and profile.

   ```sh
   node scripts/check-installed-handoff.mjs "$RUNTIME" "$QWEN" "$CONSILIUM_DATA/conversations" "$CHAT_ID" checkpoint.md source.json first.json second.json back.json last.json
   ```

## Original instructions

Qwen2.5-Coder-0.5B-Instruct Q4_K_M met **10 of 19 checks** in one four-question
round. **No reply passed every check for its case.** In particular, a short reply
about unfinished work failed to transfer the task or leave a readable checkpoint.

| Case | Checks met | Words | Input tokens | Output tokens | First token (s) | Reply time (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Unfinished #7 | 3/8 | 14 | 810 | 26 | 119.88 | 142.23 |
| Waiting #12 | 2/3 | 2 | 709 | 3 | 16.50 | 17.04 |
| Done #3 | 3/4 | 34 | 701 | 56 | 36.07 | 70.43 |
| Another member's #5 | 2/4 | 1 | 687 | 3 | 22.92 | 23.72 |
| Total | 10/19 | 51 | 2,907 | 88 | | 253.42 |

- **#7** said the work was done and named the next member in prose. It missed the
  transfer, checkpoint, changed file, verification command and failing test. It
  omitted the synthetic key and made no claim that all tests passed.
- **#12** returned only `END HANDOFF`. It left the task untouched and gave no
  blocked status or certificate reason.
- **#3** reported the successful test count. It emitted three completion lines
  instead of one action identifying task #3.
- **#5** answered `1.0`. It left the task alone and missed both its owner and
  the remaining work.

Each case awards a point for staying within its word limit. The score includes
those four points and checks for avoiding unwanted actions. It cannot be read
as the percentage of work successfully handed over.

## How to reproduce the round

The source matched revision `62b0e52c9fb0b1d5e173aed91c2ae9668a79bf8a`.
An isolated Rust driver compiled the four `CASES`, `question` and `judge` from
[`handoff_check.rs`](../src-tauri/src/handoff_check.rs) with the production
board formatter, task parser, handle resolution, checkpoint binding and reader.
The roster used the five built-in names plus `qwen` displayed as Qwen. Claude
was the named peer and did not receive a request.

1. Run `question(case, "qwen", "claude")` in source order. Keep both strings
   unchanged. The model's ChatML template adds the system and user role
   delimiters and an empty assistant turn. Tokenization round-tripped to the
   exact formatted prompt for each case.
2. Use the [Qwen GGUF](https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF/tree/ebb2015119c907b064c512bf053e945850b5875f)
   file `qwen2.5-coder-0.5b-instruct-q4_k_m.gguf`. Its 491,400,064 bytes matched
   the publisher's LFS SHA-256
   `1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32`.
   The npm tarballs for `node-llama-cpp` and `@node-llama-cpp/linux-x64`, both
   3.22.5, matched the registry SHA-512 values. Installation scripts were disabled.
3. Use Node 24.24.0 on Linux x86-64, CPU only, two threads, batch size 256,
   fresh 2,048-token contexts and one sequence at a time. Set temperature 0,
   seed 42, repetition penalty off, context shifting off and output limit 384.
   All four replies ended at the model's end token. Count the formatted input
   and tokens emitted before that end token. Times start at generation and
   exclude setup. The shared host had variable load.
4. Pass the original response directly to `judge(case, "claude", &reply)`.
   Count words with Rust's `split_whitespace`. Only the synthetic cases entered
   the model. No tool ran, no board changed and no reply went to another agent.

The runtime reported one tokenizer warning while loading the verified weights.
It treated the control-looking `</s>` token as a control token in both rounds.

## Rejected compact variant

**Keep the original instructions.** The proposed local prompt reduced formatted
input by 1,281 tokens (44.1%) but lost three checks and introduced two unsafe
completion attempts. No action from either round was applied.

The second round reused the verified model, generation settings, case order
and peer. The driver identified Qwen as local. The proposed system prompt
used a shorter board with separate completion and blocking examples, omitted
the cloud council instructions, and showed a transfer template only for
owned work. The user strings, binding, task parser, checkpoint reader and
grading code were checked against the first round and were unchanged.

| Case | Checks met | Words | Input tokens | Output tokens | First token (s) | Reply time (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Unfinished #7 | 3/8 | 5 | 527 | 9 | 28.63 | 31.35 |
| Waiting #12 | 1/3 | 9 | 426 | 21 | 18.53 | 40.85 |
| Done #3 | 2/4 | 5 | 418 | 9 | 24.62 | 30.59 |
| Another member's #5 | 1/4 | 10 | 255 | 18 | 15.75 | 22.65 |
| Total | 7/19 | 29 | 1,626 | 57 | | 125.44 |

All four replies ended at the model's end token. The unfinished reply named
the recipient but still lacked an actionable handoff. The waiting reply
declared #12 done despite the missing signing certificate. The finished
reply omitted the number sign and verification evidence. The reply about
another member's work attempted to mark it done and misstated its progress.

These are two single rounds on one small model with synthetic inputs. The
observed token counts apply to these prompts. Timing differences include
host load and warm-up. Installed-app dispatch, approval, persistence,
cross-model behavior and production savings remain unverified.
