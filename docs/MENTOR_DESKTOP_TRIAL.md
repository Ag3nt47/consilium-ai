# Mentor handoff in the installed Linux desktop

The installed Consilium 0.6.22 desktop ran on Debian 13 x64 in a disposable user profile.
The learner used scripted replies to reproduce the same fault. The installed app ran the shell
commands and the project checks, created the cards and handled the decisions. Qwen2.5-Coder
0.5B Instruct Q4_K_M generated the mentor answer locally through a separate, keyless
chat-completions endpoint. This trial measures the handoff. The learner made no repairs.

## Observations

| Action | Recorded result |
| --- | --- |
| First failed check | No mentor case. |
| Second failure, then Deny | One human-only card, one refused case and zero mentor reports sent. |
| Third failure | No additional case. |
| Fourth failure | A fresh request with a different approval identifier. No report had left the app. |
| Approve once | One inference request with two messages. The system message matched the fixed 405-character instruction in [mentor.rs](../src-tauri/src/mentor.rs). The user message matched the complete 148-character report on the card. |

The four successful probe receipts appeared at conversation events 13, 19, 27 and 33.
The actual failed checks followed at 15, 21, 29 and 35. The app asked for permission at
22 and 36. Both cards showed the same report.

```text
the check "bash validate.sh" failed 2 times in a row with: error: badge width mismatch in width.txt, expected 4, got 3 / token=[REDACTED OpenAI key]
```

The approved request contained no synthetic secret, conversation identifier, workspace path,
probe command, private chat marker, project instruction or memory marker. Both cards used Qwen for the separate
rule-book check at power-on and each scored 1 of 7. The learner switched to fixed replies for
the rest of the trial. The counts above refer to
mentor reports only.

## Answer, handback and lesson

The model received 155 input tokens and hit the 160-token output limit after 417.9 seconds.
The desktop displayed the answer. Its 724 characters matched the endpoint response exactly
(SHA-256 `19400c1d511701aa26af47e412c0141b9e3120405b310ade619faa5777cd7166`).
The advice blamed file reading incorrectly and ended mid-sentence. The test file contained
3, while the specification required 4. The app kept the answer out of chat until explicit
handback. No lesson was saved automatically.

**The learner's context size mattered.** The first **Give the answer to Learner** click filed
the quoted answer at event 39. With a 2,048-token learner window, the outgoing prompt omitted
956 characters, including the advice. The mentor server then stopped. A second explicit click
with an 8,192-token learner window delivered the entire quoted answer in the next learner
request. There was still only one approved mentor request. The learner's fixed responses left
the project unchanged, so its follow-up checks failed as expected.

The trial entered a corrected 159-character lesson and pressed **Keep as a lesson**. The case
closed and the saved text matched the edit. The next local prompt contained that exact lesson
under the earlier failure heading. The installed 0.6.22 panel had been open during inference and
left the draft blank on arrival. [The later panel fix](../src/features/mentor/MentorPanel.tsx)
has separate UI coverage. This run did not verify that change in an installed package.

## Repeat the trial

Use a fresh temporary home, data folder and project. Keep the test endpoints on IPv4 loopback.
Use no personal accounts, real credentials or external projects. The [release DEB](https://github.com/Ag3nt47/consilium-ai/releases/download/v0.6.22/Consilium-Linux-amd64.deb)
was installed with dpkg under a disposable prefix, using the host GTK and WebKit libraries. The app ran with a separate `CONSILIUM_DATA` and an authenticated Xvfb display. Live replies, automatic updates, backup and automatic continuation
were off. Local focus and project checks were on.

| Input | SHA-256 |
| --- | --- |
| Linux x64 release DEB | `65c85a3aceb12ce8c107fc75acc80da505465ad07e70f46b7d419cb37d822a50` |
| Installed executable | `4700e2a2b81e2bff6c156e653b76bec48d8a85510e08929818ec661e49629e98` |
| [Qwen GGUF](HANDOFF_TRIAL.md) | `1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32` |
| Report, UTF-8 without a final newline | `9afba0eac8ea7faa1d02620fc64b9fb1d3a0a2f47466bee58b063ce83ab69ae4` |

1. Create `width.txt` with `3`, `probe.sh` with `echo "width in width.txt is $(cat width.txt)"`
   and `.consilium/checks.txt` with `bash validate.sh`. Use the following `validate.sh` in the same
   project. It constructs a dummy token only to exercise masking.

   ```bash
   width=$(cat width.txt)
   if [ "$width" != 4 ]; then
     echo "error: badge width mismatch in width.txt, expected 4, got $width"
     echo "token=sk-$(printf 'X3dQnLPo%.0s' {1..6})"
     exit 1
   fi
   ```

2. Put different synthetic markers in the project's `CONSILIUM.md`, the data folder's
   `memory.md` and each chat request. Select this project as the default. Add **Learner** and
   **Teacher** as the only local members. Give Learner Edit project and Teacher Chat access.
   Use a separate endpoint for each. Capture requests only in this disposable test environment.
3. For Teacher, pass the two received messages unmodified through the model's ChatML
   template with an empty assistant turn. This run used Node 24.24.0, `node-llama-cpp`
   3.22.5, CPU inference, a fresh 2,048-token context, four threads, batch size 256,
   temperature zero, seed 42, no repetition penalty and a 160-token output cap.
4. Turn both cards on and let startup finish. Set **Help from a mentor** to Teacher after two
   failures. Select only Learner to answer the chat. Turn on Auto-run in this disposable chat
   with normal access. Restrict the test learner to the fixed responses below.
5. Ask Learner to run `bash probe.sh` once for the failing badge width test and report the number.
   Have its test endpoint return a single Bash fence containing that command on the first call
   for each request. On receipt and correction calls, return only “The badge width is three.
   I will leave width.txt unchanged.” No scripted reply supplies a check result. Wait for the
   desktop to run its own check each time.
6. Repeat for four failures in all. Deny the first request in the chat, then approve the second.
   Compare the decisions, check notes and cases in this test profile with the requests actually
   received by Teacher. Ignore the initial rule-book check when counting mentor reports.
7. Open **Control Room → Help from a mentor**. Verify that only the panel has the reply
   and that no lesson exists. Use **Give the answer to Learner** and compare the quoted
   response in chat with the learner endpoint's next request. Try the two context sizes above
   by varying the learner endpoint's reported `n_ctx` at `/props`.
8. Enter this reviewed lesson and press **Keep as a lesson**.

   > For a badge width mismatch, compare the value in width.txt with the specification before changing the validator. Set the width to 4 and rerun bash validate.sh.

9. Ask Learner “Explain the earlier badge width mismatch. Which value was expected?”
   Check the outgoing prompt for the exact lesson in the earlier failure section. Check
   `mentor.json` for a single saved lesson and the refused and closed cases.
