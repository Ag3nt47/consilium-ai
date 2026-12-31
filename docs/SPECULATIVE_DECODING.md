# Guess ahead: speculative decoding for llama.cpp models

A llama.cpp server can guess the next words and let the model check them together. A wrong guess is thrown away. Whether answers come sooner depends on the model, the text and the computer, so the panel measures it. Off until you turn it on.

## Which models

Local models whose launcher on this computer starts `llama-server`. For others the panel says why there is nothing to set: Ollama starts its models by itself, and LM Studio has its own settings.

## The ways to guess

- From the text so far: looks for the same words earlier in the conversation. Good for editing code and quoting. Takes no extra memory.
- With a small second model: the panel lists smaller model files near the first one and offers only those that know the same words, by the rules llama.cpp itself has. Its size counts when Consilium checks the free memory.

llama.cpp has renamed these options more than once. So Consilium reads the server's own `--help` and sets the environment variables named there. Your launcher is not changed. If the launcher sets speculative decoding itself, that counts.

A choice counts from the next start of the model. The panel says when the server still runs with an earlier one.

## Measuring

"Measure it as it runs now" asks the server for two short texts, one new and one that repeats its question, and reads the server's own clock. It also shows how many guesses were right. Only a server on this computer is asked.

The panel also says whether the server has the RPC option, with which llama.cpp shares one model's memory between computers. Consilium does not set that up.

Code: `speculation.rs`, two lines in `localpower.rs`, `src/features/speculation/`. Browser demo: `?speculation=1`.
