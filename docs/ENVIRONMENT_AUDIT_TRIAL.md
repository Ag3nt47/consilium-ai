# Document 6: read-only CLI Git status trial

**Status:** partial — Read-only environment and tool audit (🟡). No ledger
promotion. Base: `12918e7ede5737c7723e9a9b7b20b9ef8a7b84f2` (0.6.25).

## Gap and correction

The native audit already uses `-c core.fsmonitor=false` in
`prompt::audit_git_summary`. The source audit (`scripts/audit-environment.mjs`)
only passed `--no-optional-locks` to Git status. That option prevents optional
index writes, but does not prevent Git from executing a configured fsmonitor
hook. Even a successful report could execute a repository-local program that
writes to disk. The CLI now passes the same per-command fsmonitor override as
the desktop audit. It does not alter Git configuration or run any additional
command. This is not general Git sandboxing or a claim that every possible
repository-configured subprocess mechanism is disabled.

## Real command evidence

Linux, Node 24.24.0, Git 2.56.1. Sparse detached checkout in tmpfs using
existing Git objects; no repository copy, desktop, model, provider, network
or real credentials needed for the trial. A separate disposable Git repository
had one committed file, one uncommitted edit to it, a private fixture home
and an empty/nonexistent model inventory. The production audit script was
copied to that project's scripts directory so the normal CLI resolves its root
as usual. The configured executable fsmonitor hook only appended the word
`invoked` to a marker under the fixture's .git directory and exited 1, letting
Git fall back to ordinary status. No real project configuration was changed.

| Check | Main | Candidate |
|---|---|---|
| Production audit exit | 0 | 0 |
| Repository report | audit-fixture (1 tracked changes) | Same |
| Harmless hook marker | Present (8 bytes) | Absent |
| Index, config and tracked file SHA-256 | Unchanged | Unchanged |

Both invocations preserved the following digests:

- Index: `661a2a9b5652ce244a7e61280a6e38512bddc50ce20447a398322009053d17f9`
- Config: `93e396ba2930fae042ae3e35c759668578eb59046822bbc06b93bb12b0158cd7`
- Edited file: `ac44ab8401f20dc12803494210a82904c6f41004b8175fda0534cf935df09f71`

## Regression and ledger checks

The new regression creates a real repository and uses an actual Git status
positive control to check that the fixture hook is callable. It then removes
the marker, runs the production CLI, verifies both dirty and clean tracked
status (untracked fixture files excluded), checks the marker is absent, and
compares the original config and index bytes.

On unmodified main with the new test:
`node --test --test-concurrency=1 tests/audit-environment.test.mjs`
exited 1: 7 passed, 1 failed, 0 skipped. The new regression failed precisely
at "read-only audit ran the repository's fsmonitor hook" (true !== false).

On the candidate:

```sh
node --test --test-concurrency=1 tests/audit-environment.test.mjs tests/upgrade-progress.test.mjs
node scripts/upgrade-progress.mjs --check-readme
```

19 passed, 0 failed, 0 skipped, exit 0; README parity passed. An earlier
combined run passed all eight audit checks but two ledger checks could not
read files outside the initial sparse checkout; adding those exact base
files resolved both. Document 6 stays 1/5 verified and the main ledger stays
41/123. No changes to README, either ledger, or dependency/tool inventory
semantics.

## Independence and remaining acceptance

Checked all 62 open PR file lists, including #868 and #869. The CLI file blob
on main, #845, #850, #859, #865, #866, #867, #868 and #869 was
`4609c92501d3285dd1607425069e6e4ca70c2eaf`; #838 has an older blob with
the same unguarded Git invocation. The prior version validation in #845,
restored receipt identity in #866, gateway race in #867, symbol boundary
work in #868 and appointment-provider trial in #869 do not cover this gap.
No native modules are changed.

This is Linux production CLI and synthetic Git evidence only. Installed
Windows and macOS audits and current-build installed-app acceptance are
still open. The fixture hook demonstrates one specific side effect, not
complete proof that Git status on an arbitrary untrusted project is inert.

## Installed Windows Settings trial

The [Windows audit job](../.github/workflows/windows-environment-audit.yml)
runs for changes to its workflow, driver or tests from this repository and
can be dispatched on main. It verifies the published 0.6.25 installer digest
and installed version before opening the app in a disposable hosted session.
The profile, WebView, Git repository and Ollama directory are temporary.
The Council is empty and automatic installs and command approvals are off.

A synthetic chat selects `audit-project` while the default folder is empty.
Windows UI Automation opens **Settings → Tools and terminal → Local environment
audit**, chooses **Run local audit** and expands all three sections. A pass
requires the following observations from the installed app.

- Windows x86-64, branch `audit-main` and exactly one tracked change.
  A second, untracked file must stay out of the count.
- The reported tool total agrees with the individual rows, including Git
  and Node. The Ollama list has the one synthetic manifest from the
  [Linux trial](LINKED_DESKTOP_TRIAL.md#local-environment-audit).
- `@scope/trial` has a different installed version. The `alpha` development
  dependency has a different lockfile declaration despite matching versions.
- The app closes normally. Git status, 12 input digests and the executable
  digest are unchanged. No profile, report or chat is uploaded.

The report validator has separate rejection cases in
`node --test tests/windows-environment-audit.test.mjs`. Only the Windows
job exercises the installed application. This trial covers the pinned
release and the synthetic project. macOS and newer installers need
separate evidence.
