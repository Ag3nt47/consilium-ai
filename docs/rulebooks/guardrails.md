# Guardrails that do not depend on the model

Hooks, pre-commit checks, scanners and sandboxes: enforcement that holds whatever a model decides.
Keywords: guardrail, guardrails, hook, hooks, pretooluse, pre-commit, precommit, gitleaks, semgrep, bandit, codeql, sast, sandbox, container, devcontainer, policy, enforce, block, destructive

## Checklist

- Guidance tells a model what to do; a guardrail makes the wrong thing impossible. Use a guardrail for anything that must never happen.
- Block by program, not by prompt: `rm -rf`, `git push --force`, `git reset --hard`, `DROP`, disk formatting, credential files.
- A pre-commit hook runs the secret scan, the formatter, the linter and the fast tests on every commit, including an AI's.
- Scan the files an AI changed with the project's SAST tool and give the findings back to it before a human reviews.
- Run code you did not write (a generated script, a new package's install step) in a container, not on the host.
- Never bypass a hook (`--no-verify`) or weaken a check to get a change through.
- In Consilium: a command that deletes, rewrites Git history, drops a database, reads a key file or stops programs waits for the human's click even with Auto-run on. `hooks-setup` adds the pre-commit hook, `sandbox-run` the container, `cheat-check` finds silenced checks.

## Rules

### Guidance and enforcement

| | Guidance (rule books, CLAUDE.md, AGENTS.md) | Enforcement (hooks, CI, permissions) |
|---|---|---|
| Says | What good work looks like | What cannot happen |
| Fails when | The model forgets or misreads | Almost never; it is a program |
| Use for | Style, approach, judgement | Destructive commands, secrets, required checks |

- **Do:** when a rule is broken twice, turn it into a check.
- **Don't:** add a sentence to a prompt for something a five-line script can guarantee.

### Lifecycle hooks

- **Before a tool runs (PreToolUse):** refuse commands on a deny-list; refuse writes outside the project; refuse reads of key files (`.env`, `id_rsa`, `credentials`).
- **When a session stops (Stop):** summarise what was decided into the memory bank; propose a rule when the same correction was needed twice.
- **Do:** keep hooks fast (under a second) and make their refusal message say what to do instead.
- **Don't:** let a hook depend on a model's judgement.

A deny-list to start from:

```
rm -rf /            rm -rf ~           rm -rf .git
git push --force    git push -f        git reset --hard
git clean -fdx      git checkout -- .  git branch -D main
DROP DATABASE       DROP TABLE         TRUNCATE
mkfs                dd of=/dev/        chmod -R 777
curl ... | sh       wget ... | bash
```

### Pre-commit

```yaml
# .pre-commit-config.yaml
repos:
  - repo: https://github.com/gitleaks/gitleaks
    rev: v8.18.4          # pin an exact version
    hooks: [{ id: gitleaks }]
  - repo: local
    hooks:
      - { id: format, name: format, entry: npm run format:check, language: system, pass_filenames: false }
      - { id: lint,   name: lint,   entry: npm run lint,         language: system, pass_filenames: false }
      - { id: fast-tests, name: fast tests, entry: npm test -- --run --changed, language: system, pass_filenames: false }
```

- **Do:** keep it under ten seconds, or people and agents will skip it.
- **Don't:** commit with `--no-verify`. Fix what the hook reports.

### SAST gate for AI changes

- **Do:** `semgrep --config auto <changed files>`, `bandit -r <changed python>`, CodeQL in CI.
- **Do:** give the model only the finding, the file and the line, and ask for the fix.
- **Don't:** let a model mark its own finding as a false positive without a human reading it.

### Sandboxed execution

- **Do:** run generated scripts, installers and builds of unfamiliar code in a container with no credentials mounted and no network unless needed: `docker run --rm --network none -v "$PWD":/work -w /work image cmd`.
- **Do:** use a devcontainer for a project whose build runs third-party code.
- **Don't:** pipe a download into a shell on the host.
- **Why:** an install script runs with all the access you have.

### In Consilium

- What is enforced by the app: each AI's access level; every command box of a local AI needs the Run button unless Auto-run is on; a command box that deletes files, rewrites or deletes Git history, drops or empties a database (`DROP`, `TRUNCATE`, `DELETE` with no `WHERE`, `db:drop`), prints or copies a file that usually holds keys (`.env`, a private key, cloud credentials), erases a disk, stops programs or the computer, uninstalls software or runs a download straight away waits for the human's click even with Auto-run on; read-only commands that repeat or sweep the project are held back; a local AI's plan and debug modes; with Auto-run on, the project's checks are run by the app before a local AI's work counts as done; a task past the retry cap is handed over.
- What you switch on once per project: the pre-commit hook. Run `hooks-setup`; from then on Git stops a commit whose staged change holds a key or token or silences a check.
- What you choose per command: the sandbox. `sandbox-run COMMAND` runs it in a container with no network that sees only the project folder. It needs docker or podman and an image already on the computer.
- What is guidance only: scanning with a SAST tool, and lifecycle hooks of a cloud AI's own CLI, which are set in that CLI.
- Set up the project's own pre-commit hook and CI checks: they apply to every AI and every person alike.
