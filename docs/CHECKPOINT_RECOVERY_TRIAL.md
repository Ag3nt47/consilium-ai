# Recovery after an interrupted worker and night shift

On January 1, 2027 the [packaged Linux desktop](INSTALLED_MODEL_TRIAL.md)
resumed a two-step worker in the same CLI session. A separate night-shift
job kept its Git copy across restarts and received an answer from a local
model with the checkpoint in its request. These checks complement the
[byte-for-byte output offload trial](SCOPED_DIFF_TRIAL.md#offloaded-output-in-the-second-request).

## Scope

The desktop reported **0.6.22**. Its executable SHA-256 was
`4700e2a2b81e2bff6c156e653b76bec48d8a85510e08929818ec661e49629e98`.
The [comparison with main at 6b89a5a](https://github.com/Ag3nt47/consilium-ai/compare/v0.6.22...6b89a5a318a773665b959ebd6fb4d6cc1f54bfdf)
shows no changes to `workers.rs`, `worker_program.rs`, `provider_session.rs`,
`night_shift.rs`, `night_copy.rs` or `night_checkpoint.rs`. The worker
panel changed. The trial began from queued jobs in disposable profiles
and did not exercise the panel or install 0.6.24.

The desktop and Codex CLI 0.172.0-alpha.2 ran in a private Linux filesystem
with an empty account directory, an authenticated Xvfb display and synthetic
data. The CLI used a loopback Responses endpoint. The local AI card used
the chat completions endpoint on the same server. Both used CPU inference
with [Qwen2.5-Coder 0.5B Instruct Q4_K_M](HANDOFF_TRIAL.md) and the
node-llama-cpp 3.22.5 native binding. The server accepted text only,
refused authorization headers and sent no tool calls. No cloud account
or personal credentials participated.

## Persistent worker

1. Give the CLI worker read access to a disposable Git project. Enable
   automatic continuation after restart for this job. Ask for two plus
   three, then three plus four, each in one word.
2. Let the first response finish. Hold the second at the loopback server
   after generation and before delivery. Save the job JSON while its
   second attempt record still says `working` and the result is null.
3. Interrupt only the test desktop. Relaunch it with the same profile and
   CLI session directory. Compare the job, outgoing requests and answers.

| Observation | Before interruption | After restart |
|---|---|---|
| Step 1 | One cold attempt, done | Entire step record unchanged |
| Step 2 | One warm attempt, no result | Warm attempt cut off, one warm retry done |
| Provider session | ID saved after step 1 | Same ID and first answer in request history |

The three requests asked for steps 1, 2 and 2. The last one warned that
an earlier attempt was cut off. The original checkout remained clean.
With the full worker instructions Qwen returned `ADD` for both steps. In
the repeat, the adapter kept the full requests for comparison but passed
only the step sections and previous answers into inference. Qwen returned
`Five` and `Seven`. The server withheld the first `Seven`. The final
attempt took 9,983 ms. These observations make no claim about speedup
or general answer quality.

## Night shift

1. Use a second disposable Git project with one commit. Start one job in
   keep-branch mode, with automatic updates off and only the read-only
   CLI member. Require the notebook color in one word. Once Consilium
   creates its remote-free copy, add `first.txt` and commit it there as
   `Save cobalt draft`. Leave `second.txt` untracked. The **fixture**
   makes both changes. The model does not edit files.
2. Wait for the CLI reply and the job's JSON in `night-checkpoints/`.
   Interrupt the test desktop. Replace the CLI member in this disposable
   profile with the ranked local Qwen card. Keep the original job, Git
   copy, conversation, mission and checkpoint. Reopen the desktop.
3. Compare the handoff in the conversation with the actual request at the
   loopback endpoint. Check the saved answer's trigger against that handoff.
   Check the Git refs and contents again after the reply.

The initial automatic start stopped at the default 3 GiB estimate with
about 1.4 GiB free. Pointing the launcher at the actual GGUF let the app
estimate the weights with a 256 MiB reserve. A process exited during
inference under memory pressure. The next restart retained the job.
A fresh repeat later ended with SIGKILL before the first reply. These
observations are insufficient to estimate a reliability rate.
The separate rule-book probe was declined by the trial endpoint.

The local request contained the **369-byte** checkpoint exactly once.
It included the base and current commit prefixes, requirement, commit
subject, outstanding file and next action. The adapter passed the entire
checkpoint section to Qwen (112 ChatML tokens). Its 86-byte reply echoed
the next action and was recorded against the new handoff. The job still
had zero failed tries. The original repository stayed clean at its initial
commit. The copy retained both the commit and the exact draft contents.
The experiment ended while the mission was still working. It did not
verify a whole night, review, merging, paid-provider failover or other OSes.

## Recheck a private capture

Run the [read-only checker](../scripts/checkpoint-recovery-trial.mjs) with
one UTF-8 JSON object on standard input (maximum 1 MiB). Keep captures
outside the repository. The checker compares observations, so a fixture
alone cannot prove an installed run or real inference.

- `node scripts/checkpoint-recovery-trial.mjs worker` takes `before` and
  `after` job objects, `requests` (three arrays of user and assistant
  messages with string `role` and `content`), and `replies` (three generated
  strings in order, including the withheld one).
- `node scripts/checkpoint-recovery-trial.mjs night` takes `before` and
  `after` job objects from `night-shift.json`, `checkpoint` and
  `afterCheckpoint` from the corresponding job file, `prompt` from the
  receiving request, the conversation's ordered `events` array and the
  generated `answer`. Use the filenames, commit subject and card ID
  `qwen` from this trial.

Run `node --test tests/checkpoint-recovery-trial.test.mjs` for the positive
and negative controls. They require no account, server or desktop.
