# Fine-tuning local models (offline)

How to train adapters for local models from past hand-overs without touching the models in use.
Keywords: fine-tune, fine-tuning, finetune, lora, qlora, adapter, training, dataset, sft, dpo, unsloth, mlx, eval, benchmark, shadow, rollback, curate

Consilium does not train models. It can keep an opt-in log of hand-overs (Settings), and ships
`scripts/curate-handovers.mjs` and `scripts/shadow-eval.mjs` for the steps before and after
training. The guide is `docs/local-ai-training/README.md`.

## Checklist

- Serving and training are separate: the model that answers is never the one being trained, and a training job never runs inside the serving process.
- Train only on curated data: secrets and personal data removed, failed loops dropped, each example checked.
- Output is a new, versioned adapter (`adapter-v3`). Never overwrite a tag that is in use.
- Hold out an evaluation set the training never saw. Promote only when the new adapter beats the current one on it and passes every gate.
- Keep the base model and the previous adapter pinned by digest, so going back is one configuration change.
- Record for every adapter: base model digest, data snapshot, settings, evaluation results.

## Rules

### Two planes

| | Serving | Training |
|---|---|---|
| What | Stateless inference (Ollama, llama.cpp, MLX) | Offline jobs that produce adapters |
| When | All the time | When the machine is idle, or on another machine |
| Reads | Pinned model tags | A frozen snapshot of curated examples |
| Writes | Nothing | A new adapter directory, never a live tag |

- **Don't:** train on the machine while it serves if they share memory; the model in use will be pushed out.

### Curating examples

Source: tasks a local model handed over (`BEYOND:`) or failed, paired with the change a stronger AI made and a human accepted.

1. **Redact:** remove keys, tokens, passwords, e-mail addresses, names, home-folder paths, internal hostnames. Run a secret scanner over the result and drop any example it flags.
2. **Filter:** drop examples where the accepted fix was later reverted; drop loops of repeated attempts, keep at most the last failed attempt.
3. **Shape:** for supervised tuning, `{prompt, accepted answer}`. For preference tuning (DPO), `{prompt, chosen: accepted fix, rejected: failed local attempt}`.
4. **Split:** by task, not by line: every example from one task goes to the same side. Hold out at least 10%, and never fewer than 50 tasks, for evaluation.
5. **Freeze:** write the snapshot with a hash. Training reads only frozen snapshots.

- **Don't:** train on conversations the human has not agreed to use.

### Training adapters

- **Do:** LoRA or QLoRA on the base model; start small (rank 16, alpha 32, 1 to 3 epochs, learning rate 1e-4 to 2e-4) and change one setting at a time.
- **Tools:** Unsloth or TRL with CUDA on Windows and Linux; MLX-LM on Apple Silicon.
- **Do:** do a dry run first: load the data, run ten steps, save and reload the adapter, generate once.
- **Do:** write to `adapters/<base>-vN/` with a `card.md` (base digest, snapshot hash, settings, date).

### Shadow evaluation before promoting

1. Run the held-out tasks through the current model and the candidate, same prompts, same settings.
2. Score by gates, not by impression: does the output parse, type-check, lint clean, pass the task's tests, pass the secret scan.
3. Compare. Promote only if the candidate is better overall and worse on no gate.
4. Run it in shadow for a day: it answers beside the live model, its answers are logged, not used.

- **Don't:** evaluate on anything that was in the training snapshot.

### Promotion and rollback

- **Do:** promote by changing one line of configuration to the new tag (`qwen-coder:adapter-v3`).
- **Do:** keep `base` and `adapter-v(N-1)` installed and pinned by digest.
- **Rollback:** revert that one line. If it takes more than that, the setup is wrong.
