# Consilium known issues and fixes
Symptoms seen before, their causes, and the fix: check here before debugging Consilium itself.

This file ships with Consilium (`docs/known-issues.md` in the repo) and is copied into the skill
library on every start, so it is replaced on update. Add new findings to
`known-issues-notes.md` next to it, and propose lasting ones as a pull request to
`docs/known-issues.md`. Each entry: symptom, cause, fix, where in the code.

## Gemini / Antigravity
- **"Gemini tried to use a tool its access doesn't allow (Bash / ReadFile) and wrote no reply."**
  Cause: in print mode (`agy -p`), `--dangerously-skip-permissions` makes Antigravity refuse shell
  commands and reads outside the workspace (`denied_actions`). Fix (0.3.49): Unrestricted began
  passing explicit `--settings` allow rules for reads, writes, edits and `run_command(*)` on every
  OS. Antigravity 1.6.4 later changed the permission it authorizes to `command(*)`, although its
  stream still names the tool `run_command`; the current fix grants both exact permission names.
  A completed inline answer after only file-write or edit refusals
  is shown with a refusal notice. Command and read refusals, unknown refusals, and refusals without
  a completed answer remain errors without a retry. Code: `agents.rs` `antigravity_allow_rules`,
  `antigravity_reply`.
  Also check Gemini's access level on *that* computer: the Mac had it on Edit, which has no shell.
- **Gemini's first answer is slow / Antigravity "restarts every prompt".** Print mode runs one
  prompt per process and startup takes about 3-4 s. Since 0.3.49 the next process is started
  ahead and waits for its prompt (`take_spare` / `prepare_spare` in `agents.rs`); set
  `CONSILIUM_NO_WARM_AGY=1` to turn that off when debugging.
- **`failed to decode stream input: invalid character '\ufeff'`** when testing `agy` by hand from
  PowerShell: PowerShell 5 writes a BOM to the child's stdin. Test from Python or `cmd /c ... < file`.
- Test Antigravity by hand (Windows, from a folder that is not the repo):
  `cmd /c "agy --input-format stream-json --output-format stream-json --print-timeout 0s --settings {...} --add-dir <dir> -p "" < msg.json"`
  with `msg.json` = `{"event":"user","message":{"content":"..."}}` written without a BOM.

## Claude Code
- **"Claude Code denied a tool call. Access mode is Unrestricted. Denied tools include Bash."**
  Claude Code runs its own safety checks (including `Dangerous rm` on `rm`/`rmdir` with variable or
  wildcard paths) as well as any user hooks or settings rules even with
  `--dangerously-skip-permissions`. Because a council turn has nobody to answer interactive prompts,
  the call is denied and the reply is discarded. Delete a literal absolute path, or write
  `"${d:?}"/*`, which stops when the variable is empty, rather than switching the check off. If
  Consilium's command-judge hook fails to parse or judge a command, it fails closed (exit 2) and
  reports that hook failure explicitly. Code: `agents.rs` `claude_denial_reason`, `claude_reply`;
  `command_guard/mod.rs` `worker_run`, `Armed`.

## Local models (Ollama: Qwen, Llama, Phi, DeepSeek)
- **HTTP 500 “Context size has been exceeded” in a long council chat.** Some llama.cpp versions
  omit the numeric context limit from this refusal. Since the next release, Consilium recognizes
  both numbered and unnumbered refusals, then retries once against the probed window (or a
  conservative 4K fallback) with a denser token estimate. Code: `apiagent.rs`
  `context_retry_window`.
- **Slow first answer after a pause.** Ollama unloads a model after 5 idle minutes. Consilium keeps
  every local council member loaded while it is open (`ollama.rs` `keep_warm`, keep_alive 10m,
  renewed every 4 min). Check with `curl http://127.0.0.1:11434/api/ps`.
- **"empty reply"** from a local model: reasoning models put `<think>…</think>` in the reply.
  It is stripped (`apiagent.rs` `strip_think`); an empty answer is asked once more.
- **"could not connect to its server" / Ollama not running.** When Ollama stops on this computer
  while a local AI is on, Consilium shows a card that asks: restart it, keep its AIs off, or
  troubleshoot (`ollama_down.rs`). It starts nothing by itself. In the terminal, run `ollama serve`.
- Models on a data drive: set `OLLAMA_MODELS` (this PC: `D:\Ollama\models`) before `ollama pull`.
- A 7-8B model on a small GPU handles small, well-defined edits; give it focused tasks and point
  it at the runbooks in this library.
- **A local model wanders: it reads the whole project, repeats a command, asks questions it
  could answer itself, or writes a plan and does nothing.** A small model loses the request in a
  long prompt. With **Settings → Keep local AIs on the request** (on by default) it gets short
  instructions with the request restated last, and a reply that drifts is sent back to it once
  with the reason. Code: `local_focus.rs` (`focus`, `Focus::review`, `Drift::correction`). For
  work with nobody watching, also turn on Auto-run for the chat: without it every command box
  waits for a Run click.
- **"[Consilium focus] 1 command above was not run".** The second try still only looked around
  (the same command again, a sweep of the whole project, or more than six read-only commands
  with nothing changed), so the command is shown as text and not run. Send any message to let
  the AI keep looking, or name the file it should work on. Code: `local_focus.rs` `hold`.
- **A line starting `BEYOND:` in a local AI's reply.** It is saying the task needs something it
  cannot do (the internet, a missing tool, more than it can work out). Consilium hands that task
  to a cloud AI of the council with the reason, or marks it blocked when the council has none,
  and the local AI takes the next task. Code: `local_focus.rs` `hand_over`.
- **A "Local AI check" note after a local model failed.** Consilium checked it step by step
  (Ollama installed, server answering, model present, memory, disk) and lists the fix for each
  problem. Any council member can then write a line of its own: `LOCAL_AI: check @id` (asks the
  model a test question to prove it runs), `LOCAL_AI: start @id`, `LOCAL_AI: force @id` (start
  even when memory is short), `LOCAL_AI: stop @id`, `LOCAL_AI: cleanup` (frees memory held by
  idle local models; never closes apps or deletes models). Code: `local_health.rs`.
- **"… is answering right now, so it was left on" or "On and idle, but switched on by a person
  or a council member, so left on".** A stop or clean-up never touches a model that is
  answering in any conversation, and a clean-up switches off only the models Consilium started
  by itself. To free the memory of one a person switched on, write `LOCAL_AI: stop @id` once it
  has answered. Code: `local_health.rs` `answering`, `cleanup`.
- **"[Consilium check] … failed after this change, so the work is not done yet."** With Auto-run
  on, Consilium runs the project's checks when a local AI says it has finished, and holds
  `TASK: done` until they pass. If the project's checks were failing before the change, every
  task ends in a hand-over after three failures: put the checks that should count, one command a
  line, in `.consilium/checks.txt` in the project, or turn off **Settings → Check a local AI's
  work before it counts as done**. Code: `work_check.rs`.
- **"… not run: this request is in plan mode" or "… in debug mode and nothing has been seen to
  fail yet".** Local AIs are in that mode in Settings (**Local AIs work in**), or the request
  started with `/plan` or `/debug`. Start a message with `/code` to let the AI make the change.
  Code: `local_focus.rs` `Mode`.
- **Always run held back a command that reads `.env` or drops a table.** Commands that print or
  copy a file that usually holds keys, or that drop or empty a database, wait for your click, like
  a delete does. Click Run if it is what you want. Code: `runcmd.rs` `risky`.
- **A `memory/` folder appeared in my project.** An AI wrote a `MEMORY:` line, and Consilium
  saved it there for the next conversation. The files are yours to edit or delete; turn it off
  with **Settings → Keep a project memory**. Code: `memory_bank.rs`.
- **Which local model should be the favourite?** Sidebar → **Local AIs** → **Scan installed
  models** ranks every model Ollama has, including ones never added to the Council, for this
  computer's memory, processor cores and graphics card. It reads NVIDIA cards on every system,
  AMD cards on Linux and the graphics chip of an Apple Silicon Mac; with another card (Intel Arc,
  AMD on Windows) a bigger model than its pick may also run well. The favourite has a gold star beside its
  status dot and is started first when the cloud AIs run out. Code: `local_scout.rs`.
- The `kit-*` runbooks in this library (finding code, changing files, running tests, Git, GitHub,
  debugging, packages, fixing a failed build, calculating, starting a project, web resources,
  the toolbox) ship with Consilium and are replaced on update; put your own runbooks under
  other names. The same goes for the scripts in its `tools` folder.
- **A local AI should check the project or GitHub with one command.** The `tools` folder of this
  library holds `repo-status`, `ci-status`, `project-check`, `tool-check` and `edit-file`, each as
  a `.sh` (Linux, macOS) and a `.ps1` (Windows). `kit-toolbox.md` has the exact commands.
  `ci-status` needs the GitHub CLI signed in (`gh auth login`, by the human). Code: `skills.rs`
  `TOOLS`, `tool_command`.

## Turns and auto-run
- **The chat stops: no AI answers, the human's messages are not even saved, the turn stays open
  with no AI process running.** An internal lock stayed taken (a freeze). Since 0.3.49 the freeze
  guard (`stall.rs`) restarts the app after about a minute and the turn resumes; see
  `stall.log` in the data folder. Until then: quit and reopen Consilium on each computer.
- **An Auto-run chat goes quiet after a command box.** Auto-continue held back while a box looked
  unrun and never looked again. Since 0.3.49 it rechecks every 30 s (`autocontinue.rs`
  `Decision::Recheck`). Auto-run rounds follow 5 s apart and pause after 25.
- **A build was stopped after 10 minutes with no output.** A command box may now run for an hour
  (`runcmd::TIMEOUT`); Stop ends one sooner.
- **A command result arrived but its AI never answered it**: the result came in while that AI
  was mid-answer. Auto-continue (above) or any message picks it up.

## Data folder
- **Conversations vanish from the list.** A failed or racing save of `<id>.json` (title file).
  Since 0.3.47 saves go through `store::write_atomic` (unique temp file, flushed, retried
  rename, in-place fallback) and a missing title file is rebuilt from `<id>.jsonl`. Never write
  Consilium's data files from scripts while the app runs; use `consilium say <msg> -c <id>`.
- Windows: the data folder (`%APPDATA%\io.github.ag3nt47.consilium`) may be EFS-encrypted, where
  renames can fail with "not the same device"; that is why `replace_file` retries and falls back.

## Local AIs and rule books
- **A local AI ignores a rule you added.** Only the lines under `## Checklist` go into its
  instructions, and only for the rule book its request matches (the `Keywords:` line). Put the
  rule in the checklist as one line, add the words a request would use to `Keywords:`, or put it
  in `core`, which goes with every request. A model under 6B gets `core` only unless
  **Settings → Rule books → How much a local AI gets** says otherwise.
- **The Rule book check says the favourite missed a question it answered sensibly.** Answers are
  marked by the words after `=>` on the question's line in `core.md`. Add the word it used.
- **A cloud AI's `RULEBOOK: save` is refused.** The file must be inside the conversation's project
  folder and the name lower-case letters, digits and hyphens. The note in the conversation says which.
- **A local AI's commands stop running and a `BEYOND:` line appears.** The same command failed
  three times, so Consilium handed the task over. Code: `local_focus.rs` `RETRY_CAP`, `give_up`.
- **A local AI forgets its instructions in a long conversation.** Ollama loads a model with a
  4,096-token window by default and drops the start of a longer prompt. Since 0.3.83 Consilium
  reads the window and cuts the prompt itself, so the rules stay, but a small window still holds
  little. Since 0.5.0 it asks an Ollama on the same computer for 8,192 tokens when the computer has
  16 GB or more, unless the model or `OLLAMA_CONTEXT_LENGTH` says otherwise. **Local AIs → Practice
  run → Show the last result** names the window. To choose it yourself, set `OLLAMA_CONTEXT_LENGTH`
  before Ollama starts, or Context length in the Ollama app's settings. Code: `ollama_window.rs`,
  `apiagent.rs` `local_window`, `ollama.rs` `serve_window`.
- **A check is "not counted: already failing before this change".** It fails the same way on the
  project's last commit, so it is not the local AI's doing. To have it count, ask for it ("make
  the tests pass"). In a Node project an old failure still counts, because the clean copy has no
  packages; list the checks that should count in `.consilium/checks.txt`.
- **`page-check` says no browser was found.** It needs Chrome, Edge, Chromium or Brave. Set
  `PAGE_CHECK_BROWSER` to the program's full path when it is installed somewhere unusual.

## Builds, releases, updates
- **Computers don't auto-update.** The release workflow publishes only when the version in
  `package.json` has no release yet: bump `package.json`, `src-tauri/tauri.conf.json`,
  `src-tauri/Cargo.toml`, the `consilium` entry in `Cargo.lock`, and `WHATS_NEW` in `lib.rs`.
- **MSI error 2753 / the old exe stays** when reinstalling the same version: bump the version.
- **Windows says "update helper was not armed" and ends with `os error 2`.** The WMI launcher
  started the detached helper, but Rust's canonical `\\?\` profile path reached PowerShell 5.1's
  `Join-Path`. That provider cmdlet cannot map a verbatim path to a PowerShell drive, so it threw
  "drive is null" before the helper wrote its readiness record; the later missing-file error was
  only a symptom. Update scripts now receive ordinary DOS/UNC spellings and use
  `[IO.Path]::Combine`; the launcher also uses the fully qualified inbox Windows PowerShell path
  and logs bootstrap failures to `update/install.log`. Code: `update.rs` `windows_script_path`,
  `windows_control_script`, `windows_powershell`, `windows_helper_bootstrap`.
- **CI fails with a clippy error you didn't see locally.** CI runs clippy with warnings as errors:
  run `cargo clippy --lib --tests -- -D warnings` in `src-tauri` before pushing.
- **Timing tests fail locally** (`everyone_answers_at_once…`, `pairs_with_code…`) while the PC is
  busy: they measure wall-clock time. Run `cargo test --lib -- --test-threads=4`, or the one test alone.
- **C: fills up during builds**: `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_INCREMENTAL=0`, and delete
  `src-tauri/target` when done.
- **Garbled text (`â†’` for `→`) or a whole file showing as changed**: a file was rewritten with
  PowerShell's `Set-Content -Encoding utf8` (BOM, cp1252 round trip) or with CRLF line endings.
  The repo is UTF-8 without BOM, LF. Write files with
  `[IO.File]::WriteAllText($p, $text, [Text.UTF8Encoding]::new($false))`, check `git diff --stat`.

- **Cleanup reports a Git timeout during worktree removal.**
  An interrupted removal can leave missing files that Git treats as uncommitted work.
  Check the cleanup log, `git status --short`, and the worktree's branch and owner.
  A deletion may be intentional. Restore only paths confirmed to have been removed by
  the interruption. Leave uncertain changes for the owner to review. Cleanup allows
  15 minutes for each removal and one minute for each inspection.

## Working together
- Never delete a worktree, branch or folder you didn't create: another AI's uncommitted work was
  lost that way. `git worktree list` shows whose is whose (`ai/<agent>-<computer>/…` branches).
- Settings that differ per computer (access levels, council members, models) are per computer:
  fix them on the computer that has the problem.
