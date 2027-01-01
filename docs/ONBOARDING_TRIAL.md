# Onboarding a local CPU model

One independent round with Qwen2.5-Coder-0.5B-Instruct Q4_K_M **passed 2 of 3
checks**. The model preserved both marks in the longer message and produced
one valid command box. It failed the instruction to copy a code into JSON.
No generated command ran.

| Check | Outcome | Input tokens | Output tokens | First token (s) | Generation call (s) | Rust round trip (ms) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Instructions and JSON | Failed | 97 | 18 | 3.31 | 12.44 | 14,445 |
| Command format | Passed | 98 | 16 | 5.13 | 10.99 | 11,072 |
| First and last marks | Passed | 609 | 16 | 25.26 | 36.32 | 36,412 |
| Total | | 804 | 50 | | 59.75 | 61,929 |

- The first question requested the code `cobalt-0623cb` and the sum of 30 and
  41. The bare JSON contained the correct sum of 71, but its code was the
  arithmetic expression `30 + 41`.
- The second reply put a single line containing the requested `saffron-a611a2`
  in one closed Bash fence. The check examines the text only.
- The third reply contained `maple-e5e506` and `cobalt-7eef56` in that order.
  Consilium returned `holds = 1536`, the requested test size. Adding whole
  lines and the final marker made the actual test passage 1,587 characters.
  This single success does not establish the model's maximum usable context.

## Method and limits

An isolated Rust driver compiled the original `shake`, `word`, `long_text`,
`told_code` and `wrote_command` from
[`ai_onboarding.rs`](../src-tauri/src/ai_onboarding.rs), and the fence reader
and shell identification from [`runcmd.rs`](../src-tauri/src/runcmd.rs).
Source matched revision `62b0e52c9fb0b1d5e173aed91c2ae9668a79bf8a`.
The local window was 1,024 tokens. The app's three-characters-per-token
estimate reserved half for other input, leaving 1,536 characters for the
long check. No shorter retry was needed. The marks and arithmetic inputs
are generated afresh on each run.

Each question and reply crossed a local pipe. The model, verified weight
digest, pinned CPU runtime and ChatML formatting were the same as in the
[handoff trial](HANDOFF_TRIAL.md). A separate process ran the onboarding
round with fresh contexts, two CPU threads, temperature 0, seed 42, no
repetition penalty, no context shift and a limit of 128 output tokens per
reply. Every reply ended at the model's end token. Input counts include
role delimiters. Output counts exclude that end token. Generation times
exclude setup. Rust timings include the pipe and context setup. They reflect
variable load on a shared Linux host.

The driver supplied replies directly to the production checks. This trial
did not exercise installed-app onboarding, discovery, provider transport,
saved profiles, follow-up coaching, briefings or skill selection.
