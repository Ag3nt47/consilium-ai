# Git, GitHub and CI

Branches, commits, pull requests, reviews, pipelines, dependencies, releases and merge conflicts.
Keywords: git, github, branch, commit, push, pull request, pr, review, ci, pipeline, actions, workflow, merge, conflict, release, version, changelog, dependency, dependabot

## Checklist

- Work on a branch named `feat/…`, `fix/…`, `chore/…`, `hotfix/…` or `refactor/…`. Never commit to `main`.
- One purpose per commit, and each commit builds and passes its tests by itself.
- Commit messages follow Conventional Commits: `fix(pager): show the last page`.
- A pull request says: context, root cause, what changed, how it was tested, how to roll back.
- A review finding comes with proof: a failing test or the smallest input that shows the bug.
- In workflows, pin actions by commit SHA, give each job the least `permissions:` it needs, never print a secret.
- Do not add a third-party package without saying which, why, and its licence; commit the lock file with it.
- Link the pull request to its issue with `Fixes #123`. Versions follow SemVer.
- In a conflict, keep both sides' intent. Never resolve by taking your side wholesale.
- The commands for all of this are in the runbooks `kit-git` and `kit-github`.

## Rules

### Branches

- **Do:** branch from the newest `main`; one branch per task; delete it after it merges.
- **Don't:** commit to `main`, `production` or a release branch directly.
- **Why:** a branch is the unit of review and of rollback.

### Commits

Format: `type(scope): what the change does`, in the imperative, at most 72 characters.

| Type | For |
|---|---|
| `feat` | New behaviour a user can see |
| `fix` | A bug fix |
| `refactor` | Same behaviour, better structure |
| `test`, `docs`, `chore`, `perf`, `ci` | What the name says |

- **Do:** keep the diff small enough to review in ten minutes.
- **Don't:** mix a refactor with a behaviour change, or formatting with logic.
- **Don't:** commit generated files, build output, logs or secrets.

### Pull requests

A description has these parts, each filled in:

1. **Context:** the problem, with the issue number.
2. **Root cause:** for a fix, why it happened.
3. **Changes:** what was changed, by area.
4. **Testing:** the commands run and what they printed. Screenshots or a recording for UI.
5. **Rollback:** how to undo it (usually "revert this commit"; say so if a migration makes that unsafe).

### Reviewing

- **Do:** prove a bug before proposing a fix: a failing test, or the input and the wrong output.
- **Do:** separate must-fix (wrong behaviour, security, data loss) from suggestions.
- **Don't:** report a style preference the linter does not enforce.

### CI/CD pipelines

- **Do:** pin every third-party action by full commit SHA with the version in a comment.
- **Do:** set `permissions:` at the top of each workflow to `contents: read` and widen per job only as needed.
- **Don't:** use `@latest`, `@main` or `pull_request_target` with a checkout of the pull request's code.
- **Don't:** echo a secret, pass one on a command line, or expose one to a job that runs code from a fork.
- **Why:** a pipeline runs with the repository's credentials; a moved tag or a wide token is how supply-chain attacks land.

### Dependencies and supply chain

- **Do:** install from the lock file in CI (`npm ci`, `cargo build --locked`, `pip install --require-hashes`).
- **Do:** keep automated vulnerability scanning on (Dependabot or Snyk) and act on high-severity alerts first.
- **Do:** before adding a package, state its name, what it replaces, its licence and its last release date.
- **Don't:** add a package for something the standard library does in ten lines.

### Issues and releases

- **Do:** `Fixes #123` in the pull request so the issue closes on merge.
- **Do:** SemVer: breaking change raises the major, new feature the minor, fix the patch.
- **Do:** generate the changelog from commit messages; that is what Conventional Commits are for.
- **Don't:** tag or publish a release without the human asking.

### Merge conflicts

1. Read both sides and the commit messages that produced them.
2. Keep the intent of both. If they truly exclude each other, stop and ask.
3. Never drop a migration, a lock-file entry or a test from the other side.
4. Build and run the tests of both changes before continuing.
- **Don't:** resolve with "ours" or "theirs" for a whole file to make the error go away.

### What a repository must have

`README.md` (what it is, how to run it), `CONTRIBUTING.md`, `LICENSE`, `.editorconfig`, `.gitignore`, and one rules file for AIs (`CONSILIUM.md`, `AGENTS.md` or `CLAUDE.md`). When one is missing or wrong, say so; fix it only when asked.
