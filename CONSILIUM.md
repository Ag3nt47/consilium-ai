# Project notes for the council

Every AI working in this folder through Consilium receives this file. Keep it short and current.

## What this is

Consilium: a Tauri 2 desktop app (Rust back end in `src-tauri/`, React + TypeScript front end in `src/`) where several AIs and a human share one conversation.

## Build and test

- Front end: `npm run build` (type-check and bundle).
- Rust: `cargo test` and `cargo clippy --all-targets -- -D warnings` in `src-tauri/`. CI runs both on macOS, Windows and Linux, so avoid platform-only imports outside `cfg` blocks.
- App: `npm run app:build:mac` produces `src-tauri/target/release/bundle/macos/Consilium.app` without packing a `.dmg` (that step opens a Finder window that looks like an installer). `npm run app:build` builds every installer type.
- Updates: `npm run update:stage` (macOS, Windows, Linux) builds and stages a full build for the in-app **Update Now** (restart): an `.app` on macOS, the program plus a `VERSION` file in `<data>/update/next` elsewhere (and the AppImage on Linux). If only the screen changed (`src/`, nothing in `src-tauri`), `npm run update:ui` stages it for **Apply Now · instant**, which reloads the page with no restart; the script refuses when the engine differs from the installed build (fingerprint in `src-tauri/build.rs` and `scripts/backend-fingerprint.mjs`, which must stay in step).
- Privacy gate: `node scripts/check-secrets.mjs`. Never commit keys, tokens, personal paths or conversation logs.
- Disk & artifact cleanup: `npm run clean` (or `./scripts/clean.sh`) removes staging workspaces, logs, old test artifacts and `dist/`. Temporary artifacts must be inactive for an hour; active turns, builds, updates and capacity locks are preserved. `npm run clean:all` also removes the Rust build cache and cached repo clones when they are idle. Use `--dry-run` to preview reclaimed bytes.
- After an update, Consilium removes superseded installers and abandoned downloads from its staging area. The long-run schedule checks hourly and also at Windows logon. The first check records the running version. A later version change triggers cleanup of ignored frontend output idle for an hour and Cargo debug or release output idle for a day. Active builds and tests defer cleanup. Preview with `npm run clean:post-update -- --dry-run`. Run `npm run clean:schedule` again to upgrade an older Windows schedule.
- For external Cargo builds, put `clean-build-roots.json` in the Consilium data folder. For example, `{"targets":["/builds/consilium-target"],"jobRoots":["/builds/consilium-jobs"]}` names one target and a pool of Consilium jobs. Use absolute paths dedicated to generated builds. Each immediate job folder and its `target` subfolder are checked. Only recognized `debug` and `release` output is eligible. Keep backups and scripts outside these two directories.
- Long runs: `npm run health` reports what a council that has worked for days has built up (free disk, long conversations, finished worktrees) and deletes nothing. `npm run clean:long-run` then removes finished worktrees, idle worktree build caches, old session-safety snapshots and interrupted saves. A worktree goes only when it has no uncommitted or untracked files, no ignored ones that a build would not make again (such as `.env`), every commit is on the default branch (merged, rebased or squash-merged) and it was unused for a day; its branch is always kept, and conversations and task boards are never touched. `npm run clean:schedule` runs that cleanup by itself every two days, or sooner when the disk is nearly full (`--days N` to change, `npm run clean:unschedule` to stop): a launchd agent on macOS, a Task Scheduler task on Windows, a systemd user timer on Linux. After a run that mattered it posts one summary line in the newest conversation, starting `[Consilium cleanup on <computer> | automatic]`; that line is information, not a request.
- Pre-commit hook (`.githooks/pre-commit`, enable with `git config core.hooksPath .githooks`): runs the secret scan on staged files, then type-checks and tests an export of exactly what is staged, so a partial commit that picks up or misses another AI's lines is refused. Rust is left to `cargo` and CI.

### Chat files and specialist models

In **Settings → Updates**, connect a public repository you own using your signed-in GitHub CLI account. Each installation keeps its own selection. A new installation makes no app-release checks until a repository is selected. Switching repositories does not move your projects or branches.

To watch local models before installation, put a JSON array of objects with `name` and exact Ollama `model` fields in `local-model-stars.json` under the app data folder. A star flags a candidate for setup and never changes your active backup or starts a download.

On Windows, `node scripts/archive-oversized-models.mjs --computer COMPUTERNAME --drive F:` previews a transfer. Substitute the machine's actual name. Add `--apply` to allow verified archival through Consilium. The check keeps active models, requires healthy storage and skips ambiguous sizes. It never deletes model files directly.

When a chat has no project or default folder, Consilium gives it a separate empty folder under its own application data. Hover over **Chat files** to see the path. The folder belongs to this computer and is never selected as a global project. Chat-only access stays unchanged. Higher access is capped at Edit until you choose a project. Choose a project to work in an existing repository.

The long-run cleaner checks these folders after seven days of inactivity. A nonempty project needs a second unchanged inspection at least a day later. It keeps unknown files, active work, open tasks, unpushed Git changes and user-selected folders. For a disposable checkout, push the work to main and make sure the local origin/main reflects the merge. Use `npm run clean:long-run -- --dry-run` to preview.

Hover over Linked Council, Red Team AI, Blue Team AI or Harnesses to preview. Click a header to pin it and click it again to collapse. Regular Council messages and automatic backups use ordinary members. For a defensive review, open Blue Team AI, check installed models and choose one supported local specialist. Run sends one review to that model with fallback disabled. A catalogue entry does not install a model or start a server.

## How to work

- Small, focused commits with a clear message; tests with every behavior change.
- An update is not delivered until its focused commit is integrated onto `main`, pushed to `origin/main`, and GitHub checks pass on macOS, Windows and Linux. Stage or publish from that pushed `main` commit, never from an unpushed side branch.
- Before changing a file another participant may have touched this turn, re-read it.
- List reviewed offline helpers with `node scripts/offline-skills.mjs`. Pass a skill ID to load only its command and guidance. User-installed Markdown files in `~/.consilium/skills/` appear as `runbook:<name>`; open them by ID.
- For long JavaScript or TypeScript files, run `node scripts/symbol-map.mjs <file>` first, then read the relevant line ranges. To locate an inner declaration, pass the top-level function and a name filter, such as `node scripts/symbol-map.mjs src/App.tsx App send`.
- Before handing off a JavaScript or TypeScript patch, run `node scripts/local-preflight.mjs <changed-file> ...` from its worktree. Share only failed locations and the required build or test result.
- For Python, run `python scripts/python-symbol-map.py <file> --filter <name>` to find declarations offline before reading the relevant lines.
- For PowerShell, run `./scripts/powershell-symbol-map.ps1 <file> -Filter <name>` to outline functions and types without executing the source.
- Full-capacity CLI agents may use the host's native PowerShell/Command Prompt or Unix shells. Administrator/root elevation always needs a fresh REQUEST for one exact command and the normal visible OS authentication prompt; never collect or pipe credentials.
- Treat `docs/UPGRADE_STATUS.md` as the canonical backlog for the six Word blueprints. For **Request App Update**, prefer its in-progress and next items before later roadmap work and update it when work is verified.
- New AI connectors follow `docs/CONNECTORS.md`; record known issues in `self-improvement/ledger.json`.
- Ask the human (REQUEST:) before publishing a release, changing repository settings, or anything that can't be undone.
