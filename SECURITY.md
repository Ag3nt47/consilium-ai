# Security policy

## Reporting a vulnerability

Please report security problems **privately** with GitHub's [Report a vulnerability](https://github.com/Ag3nt47/consilium-ai/security/advisories/new) form, not in a public issue. Include what you found, how to reproduce it, and which version you used. You'll get an acknowledgement within a week.

## Supported versions

Only the latest release receives security fixes.

## How Consilium is built to be safe

- **No credentials unless you give them.** Consilium asks for no provider password or sign-in. With the optional Secrets vault on, it keeps the tokens and keys you type there encrypted, and sends each only to the service you gave it for; see [docs/SECRETS_VAULT.md](docs/SECRETS_VAULT.md). ChatGPT and Claude are reached through their official CLIs, which keep their own sign-ins.
- **AI turns, isolated by default.** Each AI CLI is started directly (no shell). At the default access level, *Chat only*, it runs in an empty temporary folder that is deleted afterwards, with its tools disabled (Claude Code: `--tools ""`, no MCP servers, no saved session; Codex: read-only sandbox; Gemini: plan mode). Stop and a 15-minute limit kill the CLI's whole process group.
- **Access you choose.** A council-wide default, optionally overridden per AI, applies in the conversation's project folder or the default folder: *Read project*, *Edit project* (file edits only, no shell), *Full* (the permissions you already approved in that AI's own tool; anything needing approval is refused in the background), or *Unrestricted*, which uses each tool's own bypass switch (Codex `--dangerously-bypass-approvals-and-sandbox`, Claude Code and Antigravity `--dangerously-skip-permissions`) so the AI can run any command and install software there without asking. New installs start at Chat only; raising access asks you to confirm. Only use Unrestricted with folders and a machine you're comfortable letting the AIs change.
- **Shared memory.** Council memory (`memory.md` in the app's data folder) is sent to every AI in every conversation; AIs add to it with `REMEMBER:` lines, which are dropped if they look like they contain a secret. You can edit or clear it in Settings.
- **Adding AIs.** An AI can propose a new member with an `ADD_AI:` line. Consilium adds it only after you confirm, unless you turn on "Let the AIs add other AIs without asking me". Signing in to a new AI's account always happens in your browser.
- **Bounded automation.** AI-to-AI discussion is capped at 8 rounds and stops when every AI passes or one asks the human something. A turn cut short by a quit or crash is resumed at most twice.
- **Strict content policy** in the app window: scripts only from the app itself; network access only to the GitHub releases API.
- **Setup commands are fixed strings** in the Rust code, shown in a terminal and run only after the person presses Enter.
- **Desktop updates.** GitHub release checks begin after you select a verified repository in Settings → Updates. Consilium checks the downloaded installer against the SHA-256 digest published by GitHub. Automatic installation and restart are on by default and wait for running commands to finish. You can turn this off and use **Update Now** instead. A linked computer can still request installation of a staged update.

## Repository protections

- `scripts/check-secrets.mjs` blocks API keys, tokens, private keys, credential files, conversation logs, personal home-directory paths and email addresses. It runs in CI on every push and pull request, and as a local pre-commit hook after `scripts/install-hooks.sh`.
- GitHub secret scanning with push protection, Dependabot alerts and security updates, and CodeQL code scanning (JavaScript/TypeScript, Rust, GitHub Actions) are enabled.
- Workflows run with read-only `GITHUB_TOKEN` permissions unless a job needs more.
