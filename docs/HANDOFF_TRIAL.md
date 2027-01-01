# Compact handoffs on a local CPU model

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
