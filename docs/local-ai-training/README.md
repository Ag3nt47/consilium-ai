# Fine-tuning a local model

In Settings → **Model packs & offline training**, Consilium can collect approved examples, install
an optional LoRA trainer into its own Python environment, and build offline, versioned adapters.
The existing hand-over log and command-line curation tools remain available for manual workflows.

## In-app workflow

1. Enable the approved traces collector. Select a specific AI reply, or paste a task and an accepted
   diff or preferred spoken summary. Review the fields and click **Approve this trace**. Consilium
   stores the approved examples in `training/datasets/approved_traces.jsonl` in its local data folder.
2. Install the optional LoRA runtime with Python already installed, or choose QLoRA for a compatible
   CUDA-enabled PyTorch installation. The app keeps this runtime outside the repository.
3. Choose a local Hugging Face base-model directory containing `config.json`, tokenizer files and
   safetensors weights. Choose the matching, downloaded Ollama base-model tag. Train a new adapter.
   The trainer reads local weights only and saves a separate version. At least 25 independent
   prompts provide five training examples and twenty evaluation prompts. Longer examples that do
   not fit the training context are skipped and the run requires at least five usable examples.
4. Prepare the Ollama export. This merges the adapter into a separate safetensors checkpoint and
   writes a Modelfile usable by Ollama's model-directory importer. The merged checkpoint needs disk
   space for another copy of the model's weights. The versioned adapter is retained separately.
5. Create and evaluate the new Ollama tag. Held-out prompts compare its answers with the original
   recorded base tag. The same coarse word-overlap gate as the command-line workflow below applies.
6. Activate a passing version for a matching local Ollama AI, or roll back to that AI's previously
   selected model. A changed model tag must be evaluated again before activation.

The optional training and merge integration is implemented. A real-model training and promotion
run still needs validation on the target hardware and model family. The manual tools below can
also be used to curate and evaluate a separate dataset.

## Manual hand-over workflow

1. **Collect.** In Consilium, Settings → turn on *Keep a log of hand-overs for fine-tuning*. It is
   off by default. From then on, each time a local AI hands a request to a cloud AI, Consilium
   appends the request, the local attempt and the cloud AI's next reply to `logs/handovers.jsonl`
   in its data folder. Keys and tokens are masked and your home folder is shortened before
   anything is written. Nothing is uploaded.

   A pending hand-over survives restart while logging stays on. Only the latest hand-over
   to the same cloud AI in the same conversation can receive its next nonempty reply.
   Switching logging off ends the pairing, including for a local attempt still in progress.
   Switching it back on starts a new opt-in period. The app uses a random identifier to
   separate these periods and keeps no second copy of the messages for recovery.

   Turning logging off leaves existing records in place. To clear them, turn logging off,
   close Consilium and remove both `logs/handovers.jsonl` and `logs/handovers.1.jsonl`
   from its data folder. Only the active file is used for recovery. It rotates near 20 MiB.
   Review examples before sharing or training. Masking cannot catch every private detail.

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

The legacy hand-over log records replies for manual curation without recording human approval.
Use the in-app collector for examples explicitly approved by the person training the model.
