# Persistent-worker restart trial

This is a local synthetic check for the restart boundary in Document 4's
**Persistent workers and stall recovery** row. It uses a temporary profile and
JSON checkpoint, not a user's profile, provider credentials or a real model.

## Run

```sh
node scripts/check-worker-restart-trial.mjs
node --test tests/worker-recovery.test.mjs
```

The trial writes one interrupted edit job, reloads it from disk, and checks that
an active save is not resumed prematurely. After the save settles, the restored
job resumes only its second unfinished step, retains edit access, and refuses a
changed project or checkpoint revision. Filling that step removes the resume
checkpoint. The focused Node suite also checks the same checkpoint invariants
and the cold/warm latency accounting.

Observed locally on 2027-01-01:

| Check | Result |
|---|---|
| Temporary-profile restart trial | 7 assertions passed |
| Focused worker recovery suite | 4 tests passed |
| Personal data or external credentials | none used |

This supplements the browser start-options fixture in
[`scripts/check-worker-start-ui.mjs`](../scripts/check-worker-start-ui.mjs).
Installed restart behavior and cold/warm timings with real Claude Code or Codex
providers remain open, so the ledger row stays partially verified.
