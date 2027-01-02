# Cleanup approval in the installed Linux desktop

Consilium 0.6.24 rejected a selection when one branch moved before the
request. On a fresh request the app deleted two of the four approved items.
It kept the two that changed after review and explained both decisions in
the chat. Git, the files on disk and the conversation journal agreed.

## What ran

Astra ran the [interactive trial](../scripts/cleanup-trial.mjs) on Debian 13
amd64 with Git 2.56.1 and Node 24.24.0. The isolated package database reported
`install ok installed` for version 0.6.24. The binary reported the same version
and matched the executable inside the [Linux DEB](https://github.com/Ag3nt47/consilium-ai/releases/download/v0.6.24/Consilium-Linux-amd64.deb).

| File | SHA-256 |
|---|---|
| DEB | `770178878151d2c7d17b15f7ef5dd45b26201c791b433f1436070bd56ea37f75` |
| Installed executable | `16a8ea0e2f0d494dd1532b2131de85c11c8dfcd82e88de6ff1ca979c7380b0e1` |

The app ran offline with a disposable home, profile, local Git project and
authenticated Xvfb display. Keyboard and pointer events drove its 1240 × 820
window. Two launches ended under memory pressure before any selection.
The completed run used a reduced PATH, with effects and WebKit JIT disabled.
No provider, personal project or linked device participated.

## What the desktop and disk showed

The fixture made five local clones with the completed-copy marker used by
[the night shift](../src-tauri/src/night_copy.rs). It set their parent folders'
modification times two hours back to pass the one-hour age check. The clones
held synthetic files. No actual night-shift job ran.

1. **Control Room → Clear up after finished work** listed three copies and
   two merged branches under **Can go**. **Stays** named the uncommitted
   changes in `dirty` and possible private data inside a generated folder in
   `private`. The unrelated branch `personal` was absent.
2. With four items selected, the trial moved `consilium/night-moved` from
   the base commit to the current tip of `main`. Both commits were merged.
   **Delete the chosen** reported a changed selection and posted no request.
   **Look again** cleared all four checks.
3. Selecting the same four names again posted one human-only card. All
   four saved items matched the new revision. Both branch entries named the
   disposable project. The copies and branches still existed before approval.
4. Before the window received **Approve**, the trial added `new.txt` to
   `late` and moved the same branch back to the base commit. The journal
   recorded the request, its exact approval and the deletion report as
   entries 5, 6 and 7. The report said “Deleted 2 pieces.” and identified
   both changed items.

| Item | Result after approval |
|---|---|
| `clean` and `consilium/night-merged` | Copy folder and branch gone |
| `late` and `consilium/night-moved` | New file intact and branch at the base commit |
| `spare` | Unselected copy and its build output intact |
| `private` and `dirty` | Ignored `target/.env.local` and untracked `pending.txt` intact |
| Project | Clean working tree, tracked source unchanged, `main` and `personal` at the original tip |

## Repeat on another installation

Use a disposable OS account or VM with Git and Node. Close other Consilium
instances in that account. Start `node scripts/cleanup-trial.mjs` from the
repository in an interactive terminal. It creates a new temporary directory
and prints its profile path. In a second terminal set `CONSILIUM_DATA` to
that exact profile for the installed executable and launch it directly.

Open **Cleanup trial**. Stop if the conversation or project differs from the
fixture. Follow the prompts in the first terminal, pressing Enter there at
each pause. Review the visible reasons, error and card in the app. Approve
only the four named test items after the script confirms the pending action
and introduces both late changes. The script leaves the temporary directory
available for inspection. Close the app before disposing of the fixture.

The script checks saved state. The operator checks the visible text and
selection reset. The stricter journal checks added after the run also passed
on the saved seven-entry log. Run `node --test tests/cleanup-trial.test.mjs`
for rejection cases with synthetic events.

Installed Windows and macOS checks remain open. Repeat the steps on both
systems and record the package versions, observed decisions and disk checks
before changing the [Document 4 status](UPGRADE_STATUS.md).

## Disposable Windows runner

The [Windows workflow](../.github/workflows/windows-cleanup.yml) pins the
published 0.6.25 installer by SHA-256 and checks its installed product
version. It runs on a GitHub-hosted Windows desktop for changes to this
fixture in same-repository pull requests to main, or by manual dispatch on
main. The release contains the same cleanup and approval implementation as
0.6.26. The trial exercises that published binary only.

The [driver](../scripts/windows-cleanup-trial.mjs) uses the same synthetic
Git repositories, journal and disk checks as the interactive trial. It
launches the app with an empty Council and a new WebView profile. Windows
UI Automation checks the two reasons for keeping copies, selects four rows,
observes the stale selection refusal and checks the cleared boxes on refresh.
Before approval, the driver compares the saved action with the exact four
items and revisions and checks that no answer has arrived. After both late
changes it selects the matching question in **Waiting for you**. After the
app closes normally, Git, disk and the journal must agree with the table
above. The workflow logs the result and executable digest. No desktop data
or project files are uploaded.

A passing run establishes the Windows result for that installer. It cannot
establish the result on macOS or for a later release.
