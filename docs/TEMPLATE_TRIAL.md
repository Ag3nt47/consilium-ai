# A planning step with and without the app template

Consilium’s **App, from idea to release** template and a short manual brief were used to draft the same first step. Each request asked for the scope, exclusions and main risk in three short lines in `docs/plan.md`. Each response was a draft only. No commands ran and no model output was written to a project.

| Task | Brief | Turns | Input tokens | Output tokens | Seconds | All three headings on their own content lines |
|---|---|---:|---:|---:|---:|---|
| Garden watering | Manual | 1 | 92 | 128 | 131.32 | No |
| Garden watering | Template | 1 | 193 | 47 | 54.23 | Yes |
| Library due dates | Template | 1 | 193 | 128 | 175.33 | No |
| Library due dates | Manual | 1 | 92 | 128 | 206.87 | No |

The template added 101 input tokens per request. Three replies reached the 128-token ceiling. The one that finished followed the heading format, but described the absence of commands as the main risk. The other template response repeated parts of the assignment. **Neither method produced a plan ready to use for both tasks.** A heading check only tests formatting.

This small CPU trial ran alongside other jobs, so elapsed times cannot establish a speed advantage. It covered individual planning drafts with a single small model. A comparison of full missions with independent reviewers, retries and checked files remains open.

## Repeat the test

Use the local Qwen2.5-Coder 0.5B Instruct Q4_K_M GGUF and CPU runtime described in [the handoff trial](HANDOFF_TRIAL.md). The second argument is the directory containing the installed `node_modules` folder. No model or runtime is downloaded by this test.

```sh
node scripts/check-template-trial.mjs "$MODEL" "$RUNTIME"
```

The script calls the app’s template and step functions, alternates the order of the briefs, uses fresh contexts and prints each draft with its counts. Times cover generation including prompt processing. The runtime warned about the model’s end token. Review the text as well as the headings and stop reason.
