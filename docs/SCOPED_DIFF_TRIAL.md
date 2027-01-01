# Scoped Git patches in the installed Linux desktop

Two live requests to Qwen included all five changed file names in Git status and
only the change to `agent.js` in the diff. In each request this saved **743 input
tokens** compared with putting the first 2,000 bytes of the unfiltered patch and
the truncation notice in the same prompt. Project search and the architecture
map independently excluded the other files.

## What was measured

The [installed 0.6.22 Linux package](INSTALLED_MODEL_TRIAL.md) ran in a separate
profile on an authenticated virtual display. The only member was
[Qwen2.5-Coder 0.5B Instruct Q4_K_M](HANDOFF_TRIAL.md), running on the CPU with
node-llama-cpp 3.22.5 over loopback. Its access was **Read project**. Automatic
approvals were off. A temporary repository held synthetic text only.

| Input | First request | Second request |
|---|---:|---:|
| Model context, tokens | 4,096 | 8,192 |
| Actual input, tokens | 2,173 | 3,140 |
| Same input with bounded unfiltered patch, tokens | 2,916 | 3,883 |
| Same input with entire raw patch, tokens | 4,413 | 5,380 |

The server tokenized each complete ChatML prompt with the model's tokenizer and
checked that decoding returned the original text. The first turn's saved usage
also reported 2,173 input tokens and 24 output tokens. Only the first two letters
of the intended test question reached the first turn. Qwen repeated an earlier
question. The second request used the complete text `export const sunkey` and
included a passage citing `agent.js:1-1`. These measurements concern input size
and file selection. They say nothing about answer quality or average savings.

The last two rows are tokenizer comparisons. Only the actual requests entered
inference. For each comparison, change just the diff in the received request,
keeping all surrounding whitespace and all other fields fixed. The bounded
comparison uses the [local excerpt limit](../src-tauri/src/prompt.rs) and its
exact truncation notice. A real change to this limit could also affect the
conversation history budget.

## Repeat the file checks

Use an empty temporary directory with no remote. The following creates a
fixture commit there and leaves changes to five tracked files.

```sh
set -eu
trial=$(mktemp -d)
cd "$trial"
git init -q --initial-branch=trial
mkdir .consilium
printf '%s\n' 'codegen.js linguist-generated' > .gitattributes
printf '%s\n' private.js > .consilium/ignore
for path in agent.js codegen.js private.js tool.min.js Cargo.lock
do
    printf '%s\n' initial > "$path"
done
git add -- .consilium/ignore .gitattributes agent.js codegen.js private.js tool.min.js Cargo.lock
git -c user.name=Test -c user.email=fixture commit -qm 'Fixture baseline'
printf '%s\n' 'export const sunkey = "marigold"' > agent.js
for pair in codegen.js:generatedonly private.js:ignoredonly tool.min.js:minifiedonly Cargo.lock:lockedonly
do
    awk -v mark="${pair#*:}" 'BEGIN { for (i=0; i<50; ++i) print "// sunkey " mark " " i }' > "${pair%:*}"
done
git status --short
git diff HEAD --no-ext-diff --no-textconv --no-color --unified=1 -- . | wc -c
git diff HEAD --no-ext-diff --no-textconv --no-color --unified=1 -- agent.js | wc -c
```

1. Open that project in a fresh installed chat. The raw diff was 5,912 bytes.
   The source patch alone was 148 bytes. Both counts include the final newline.
   Check the request in memory at the loopback server. The diff section exactly
   matched the source patch with its final newline trimmed. No excluded marker
   appeared in either request. All five names were in the status section.
2. In **Search project files and notes**, prepare the index and search for
   `sunkey`. Every changed file contains the word. The desktop found one
   passage in `agent.js`. Replace the ignore rule with a comment and repeat.
   Three passages now matched in two files, including `private.js`. Restoring
   the rule and repeating the check returned one passage again.
3. In **3D view of the work**, open **Architecture** and **Show as a list**.
   The list contained only `agent.js`. Enable **Give the AIs passages that fit**
   and send `export const sunkey` to the local model. Check that only the
   source file appears in the quoted project passages.

For the token comparison, trim the final newline of each Git output. Replace
the live diff section with the raw output for the full comparison. For the
bounded comparison trim the first 2,000 bytes of the ASCII output and append
a newline and `… diff truncated; inspect the workspace for the complete change`.
Count the full prompt each time. The two actual prompts had different earlier
messages, system instructions and context sizes. The file checks and the
difference between token counts are the useful comparisons.

## Offloaded output in the second request

The synthetic transcript included 12 older progress messages with 1,440 spaces
between their opening and closing text. A later log consisted of five lines,
joined by LF with no trailing newline. The lines were `Build output begins.`,
5,200 spaces, `error: the failing module is sunflower`, 5,200 spaces and
`Build output ends.`. The same log appeared twice in the conversation.

- The single saved file `offload/3e52476fd3e680b0.txt` matched the 10,480-byte
  input byte for byte. Its SHA-256 was
  `3e52476fd3e680b0bcea4351870d399d28e67646b706f44d05ed16b5cf8b5002`.
- The live prompt showed the reference, both ends and the error from the
  middle. Its omission notice reported 8,560 characters. The full text was
  absent. The 1,909-byte handoff file summarized 18 earlier messages. Its
  digest matched the text sent to the model.
- The pending turn journal named the exact human message dispatched to Qwen.
  Recovery after interruption, night-shift transfer and persistent provider
  sessions require separate checks.

The installed version understands the bare `linguist-generated` attribute.
The later 0.6.23 change for the string value `linguist-generated=true` still
requires separate native CI and installed verification on that build.
