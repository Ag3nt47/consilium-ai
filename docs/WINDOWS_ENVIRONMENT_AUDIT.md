# Installed Windows environment audit

The [Windows workflow](../.github/workflows/windows-environment-audit.yml)
repeats the [installed Linux audit](LINKED_DESKTOP_TRIAL.md) on a disposable
GitHub-hosted desktop. It runs on changes to this check in a same-repository
pull request to main, or by manual dispatch on main. The workflow verifies
the published 0.6.25 Setup SHA-256 and installed product version. Update the
version, commit and installer digest together when testing a newer package.

The driver starts the installed app with a fresh WebView, an empty Council,
updates disabled and a new conversation pointing at `audit-project`.
That repository has no remote. A separate empty folder is the default
workspace.
Windows UI Automation opens **Settings → Tools and terminal → Local
environment audit**, chooses **Run local audit** and expands the three
result sections. The driver reads only the shared report. If a WebView
omits tool rows from static text, a scoped text range or the names of
leaf controls can supply the full report. The grader checks a single
view and never combines fragments from different views.

| Observation | Required result |
| --- | --- |
| Platform and Git | Windows x86-64, audit-project on audit-main, one tracked change. A second file is untracked. |
| Tools | Git and Node found. All 18 tool names appear once, in order. The reported count matches the rows. |
| @scope/trial | Requested ^1, locked 1.2.3, installed 1.2.2. Installed version differs. |
| alpha | Requested ^3, lock declaration ^2, locked and installed 3.1.0. Lockfile mismatch. |
| Ollama | One synthetic manifest named registry.local/library/test-ai:trial. No model weights. |

After normal close, the Git status, installed executable and twelve file
digests must agree with the baseline. The files include Git config, index,
HEAD and branch ref, five working files, both ignored npm manifests and
the model manifest. Only aggregate results and executable identity are
logged. The temporary WebView report stays on the runner.

Run `node --test tests/windows-environment-audit.test.mjs` to exercise the
grader and file checks without a desktop. Installed evidence requires the
Windows job. macOS, real local models and changes made after 0.6.25 need
separate trials.
