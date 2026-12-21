# Local models: routing, speed and hardware

Which local model for which task, how much rule text each size gets, and how to keep a local runtime fast.
Keywords: ollama, llama.cpp, lm studio, vllm, mlx, local model, model size, routing, router, quantization, context window, kv cache, prompt cache, speculative decoding, tokens per second, slow, vram, gpu, hardware

## Checklist

- Match the task to the model: the smallest model that does it well, a larger one for work across files, a cloud AI for design and for anything that failed three times.
- A model under 6 billion parameters gets the core rules only. More text makes it worse, not better.
- Keep the start of the prompt identical from turn to turn so the runtime reuses its cache; put what changes at the end.
- Keep the model loaded between turns (`keep_alive`) while work is going on; unload it when the memory is needed.
- Set the context window on purpose. Too small cuts the request off; too large slows every token.
- Prefer a 4-bit or better quantisation. Below 4 bits accuracy drops faster than size.
- Pin a model by its exact tag or digest so an update cannot change behaviour unnoticed.

## Rules

### Which model for which task

| Model size | Good at | Rule text it gets in Consilium |
|---|---|---|
| Under 6B (Phi-4-mini 3.8B, Llama 3.2 3B) | Triage, formatting, lint fixes, one-function edits, commit messages | Core + local-reliability checklists |
| 6B to 19B, general (Llama 3 8B) | Summaries, boilerplate, documentation | Core + local-reliability checklists |
| 6B to 19B, trained for code (Qwen coder 7B and 14B) | Feature edits in one or two files, tests, small refactors | Core + local-reliability + one matched rule book |
| 20B and up (Qwen coder 32B, Llama 3 70B) | Refactors, tests, structured UI, review | Core + local-reliability + up to two matched rule books |
| Reasoning models (DeepSeek-R1, QwQ) | Root-cause analysis, planning an algorithm, reviewing a diff | Core + local-reliability + `verify` and the matched rule book |
| Cloud AI | Design across many files, new problems, anything past the retry cap | The pointer to these rule books |

- **Do:** hand over with `BEYOND:` instead of struggling. The `verify` rule book sets the cap at three failures of the same check.
- **Do:** change the depth in Settings, Rule books, when a model handles more or less than its size suggests.
- **Why:** small models lose the request when the instructions grow; large ones use the extra rules.

### Prompt and KV cache reuse

- **Do:** keep the system prompt and the earlier conversation byte-for-byte the same between turns. Consilium puts values that change (status, usage, the focus brief) after the transcript for this reason.
- **Ollama:** the cache is reused while the model stays loaded and the prefix matches. Set `OLLAMA_KEEP_ALIVE=30m` or pass `keep_alive` per request.
- **llama.cpp server:** send `"cache_prompt": true`; use one slot per conversation (`--parallel`).
- **LM Studio and vLLM:** prefix caching is on by default; keep the prefix stable.
- **Don't:** put a timestamp, a random id or a reordered list near the top of a prompt.

### Context window

- **Do:** set it explicitly (`num_ctx` in Ollama, `-c` in llama.cpp). 8k suits one-file edits; 16k to 32k suits work across files if memory allows.
- **Do:** check memory after loading: the context costs memory on top of the model file.
- **Don't:** assume the runtime's default (often 2k or 4k): a long prompt is cut silently from the top.

### Speculative decoding

- **What:** a small draft model proposes tokens and the main model accepts or rejects them; output is the same, speed improves when they agree often.
- **llama.cpp:** `--model-draft <small.gguf>` beside the main model; pick a draft from the same family (for example a 0.5B to 1.5B coder for a 32B coder).
- **Do:** measure tokens per second before and after; keep it only if it is faster on your hardware.
- **Don't:** enable it when memory is already tight: the draft model needs room too.

### Hardware

- **Do:** fit the whole model in graphics memory when there is a card; a model split between card and processor runs at the slower speed.
- **Do:** on a processor only, expect about a usable pace up to two billion parameters per core.
- **Do:** let Consilium's scout (Settings, Local AIs) rank the installed models for this computer; it marks its pick with a gold star.
- **Don't:** run two large models at once unless both fit in memory together.
