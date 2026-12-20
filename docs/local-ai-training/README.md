# Fine-tuning a local model from hand-overs

This is the offline side of Consilium's local AIs. It is separate from the running app on purpose:
the app only *serves* models, and nothing here changes a model the app is using.

**Status:** the log, the curation script and the promotion gate are built and tested. The training
step itself is not: `lora-config.example.json` is a dry-run starting point that has never been
trained with, and the promotion gate has not been run against a real model. Treat every number in
the config as something to check against your trainer's own documentation.

## The steps

1. **Collect.** In Consilium, Settings → turn on *Keep a log of hand-overs for fine-tuning*. It is
   off by default. From then on, each time a local AI hands a request to a cloud AI, Consilium
   appends the request, the local attempt and the cloud AI's next reply to `logs/handovers.jsonl`
   in its data folder. Keys and tokens are masked and your home folder is shortened before
   anything is written. Nothing is uploaded.

2. **Curate.** Outside the app:

   ```bash
   node scripts/curate-handovers.mjs "<data folder>/logs/handovers.jsonl" ~/consilium-training --dry-run
   node scripts/curate-handovers.mjs "<data folder>/logs/handovers.jsonl" ~/consilium-training
   ```

   It pairs each hand-over with its resolution and drops what should not be learned from:
   hand-overs nobody resolved, repeats, attempts that are one command over and over, text that is
   too short, and any pair that still holds something shaped like a secret. Email addresses and
   home folders are replaced. It writes:

   | File | What it holds |
   |---|---|
   | `sft.jsonl` | `{"messages": [user request, assistant answer]}`: the cloud AI's answer as the target |
   | `dpo.jsonl` | `{"prompt", "chosen", "rejected"}`: the cloud answer preferred over the local attempt |
   | `eval.jsonl` | About one request in ten, held out of training, for step 4 |
   | `report.json` | How many pairs, how many dropped and why, and which models they came from |

   It refuses to write into a Git project, because this is conversation text and must not be
   committed. **Read the files before you train on them.** A cloud AI's reply is not always right,
   and the script cannot tell.

3. **Train an adapter, never the live model.** Use the trainer you prefer (for example Unsloth or
   TRL on a CUDA machine, MLX-LM on Apple Silicon) with `sft.jsonl`, starting from
   `lora-config.example.json`. Give the result a new name with a version, such as
   `qwen2.5-coder:7b-adapter-v1`. Do not write over the tag Consilium uses.

4. **Shadow-test before promoting.**

   ```bash
   node scripts/shadow-eval.mjs --eval ~/consilium-training/eval.jsonl \
     --base qwen2.5-coder:7b --candidate qwen2.5-coder:7b-adapter-v1 --out ~/consilium-training/promotion.json
   ```

   Both models answer the held-out requests through Ollama. The candidate may be promoted only
   when all of these hold: at least 20 held-out requests; its average score is better than the
   base by the margin; it is clearly worse on at most one request in ten; and it gives no more
   empty or check-silencing answers than the base. The script changes nothing either way.

   The score is word overlap with the cloud AI's answer. That is a coarse measure: it says
   whether the candidate moved towards those answers, not whether its code is correct. Run the
   project's own tests on what the candidate writes before you rely on it.

5. **Promote and roll back by choosing a tag.** To use the candidate, choose it for the local AI
   in Consilium. To go back, choose the base tag again. Because the adapter was added beside the
   base and never written over it, going back is one setting.

## What is not here

- The training run itself. No adapter has been trained with this pipeline.
- Automatic promotion. A person reads the report and chooses the tag.
- Approval tracking. The log records the cloud AI's next reply, not whether you accepted it.
