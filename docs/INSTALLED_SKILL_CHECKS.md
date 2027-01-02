# Offline check of packaged skills

Run [check-installed-skills.mjs](../scripts/check-installed-skills.mjs) with the absolute path to a
trusted Consilium executable. The script uses only Node built-ins and can be copied to a machine
without the source tree. Use Node 22 or later and a local temporary folder that allows script
execution. Linux and macOS need Bash, Git 2.28 or later and the usual system utilities. Windows
needs Windows PowerShell and Git for Windows in its standard Program Files location.

Substitute the actual executable path for your installation.

```sh
node scripts/check-installed-skills.mjs /usr/bin/consilium
node scripts/check-installed-skills.mjs /Applications/Consilium.app/Contents/MacOS/consilium
```

```powershell
node scripts/check-installed-skills.mjs "C:\Program Files\Consilium\consilium.exe"
```

A successful run prints JSON with the host platform, Node architecture, executable SHA-256,
runbook count, shell, direct checks and simulated dependencies. Record it alongside the package
version, installer checksum and installation method. An unexpected result, missing dependency or
timeout causes a nonzero exit. Each child process has a 30-second limit.

On Windows, the checker turns off PowerShell module discovery only for `tool-check`
after loading the argument parser. This keeps missing executable names from triggering
a search through installed modules. The packaged script still probes the restricted
PATH and must report a real Git version. The checker never copies a newer script into
an installed release.

The source version of `tool-check.ps1` uses Windows PowerShell 5.1 process arguments,
drains both output pipes during execution and waits up to two seconds per program.
After 20 seconds it marks remaining probes as unchecked. These changes to the bundled
script take effect in a new build. On Windows, `node --test tests/windows-tool-check.test.mjs`
checks Git, a slow executable and batch launchers under Windows PowerShell. An optional
Unix run with `CONSILIUM_TEST_PWSH` set to an absolute PowerShell executable uses
stand-ins and cannot verify Windows compatibility.

## What runs

The checker from 0.6.23 expects the CommonJS TypeScript support introduced in 0.6.22. To check an earlier package, use the corresponding revision of the checker.

The checker starts `consilium new "Offline acceptance fixture"` with a new temporary home,
data folder, skills folder and empty council. Automatic updates are off. It checks the new
conversation and all 16 runbook files, verifies the toolbox commands point to the emitted
scripts, and checks that each tool has both a Bash and PowerShell version. Only the host's shell
version runs. The checker never substitutes scripts from the source checkout.

The project is a disposable Git repository with a synthetic local commit. The checker supplies
a restricted executable search path, excludes inherited credentials and shell profiles, disables
Git transport, and removes the temporary tree on success or failure. It makes no request to a
model, starts no browser or container, and installs nothing. These controls assume a trusted
executable. For enforced network isolation, run on a disconnected host.

| Emitted tool | Behavior checked |
| --- | --- |
| `repo-status` | Reports the synthetic branch, clean baseline and later change. |
| `project-check` | Identifies a Rust manifest and reports build and test commands. |
| `tool-check` | Reads the local Git version. |
| `edit-file` | Edits a unique match literally, preserves CRLF and refuses ambiguous text. |
| `cheat-check` | Accepts a clean edit and identifies a deliberately skipped test by file and line. |
| `docs-search` | Finds both .d.ts and .d.cts declarations in a synthetic dependency and reports an absent name. |
| `hooks-setup` | Adds and removes its own hook and preserves a pre-existing hook. |
| `ci-status` | Handles a missing remote and parses a successful check from a stand-in GitHub CLI. |
| `page-check` | Rejects an external URL and distinguishes a nonempty page from a blank one using simulated browser output. |
| `sandbox-run` | A stand-in engine checks the network, capability and privilege flags without executing a container. |

For regression tests, run `node --test tests/installed-skills.test.mjs`. Those tests use a
source fixture and do not provide evidence of an installed app.

## Recorded result

The Linux x64 **0.6.4** executable extracted from the release DEB passed all ten checks with
Node 24.24.0, Bash 5.2.37 and Git 2.47.3. It emitted 16 runbooks and 20 scripts. Seven tools
ran directly and three used the simulated dependencies listed above.

| Artifact | SHA-256 |
| --- | --- |
| Release DEB | `cc0acc301190eb4745dc4ed03ed3ff32a059b28aaaccb77487e052bbb5b9b436` |
| Extracted executable | `02dd70a8a3e71c8ccafcfd43d6261d508978f1470eec4fed33e3b25fd045e155` |

[Stage 3](DEPLOYMENT_GATES.md) remains closed. The Linux run used an extracted binary. An
installed copy on Linux, macOS and Windows still needs verification. The check covers CLI
seeding and shell behavior. Desktop interaction, model selection of runbooks, live GitHub
checks, browser rendering and container isolation remain outside this evidence.

## Repeating one release on three systems

The [installed skill check](../.github/workflows/installed-skills.yml) uses a fresh
hosted runner for each operating system. It checks the SHA-256 of each public
installer before installing the DEB, copying the app from the DMG to the runner’s
Applications folder or running Windows Setup. A version mismatch stops the job.
The log records the installer and executable digests and the checks that ran.

The workflow runs when the checker or its workflow changes on main. For another
release, review and update the version and all three asset digests together.
The workflow has read access and cannot publish or modify a release. A passing
run covers the checks above, including the three simulated dependencies.

On 2027-01-01, [the main-branch rerun 53171248918](https://github.com/Ag3nt47/consilium-ai/actions/runs/53171248918)
at 6b89a5a passed all three pinned **0.6.22** installed jobs: Linux DEB, Windows Setup
and macOS DMG. Each job verified the pinned digest and the installed version before
running the emitted tools. The Windows job had timed out in an earlier run of that
same package. The rerun establishes the bounded checker behavior, not installation of
0.6.24 or a real authenticated GitHub CLI query. The exact 0.6.24 candidate separately
passed the hosted Windows PowerShell duplicate-path probe and full native CI.

## Real-browser page-check acceptance (optional)

The default checker deliberately keeps the browser simulated. For the packaged page-check tool's
remaining acceptance, pass `--browser /absolute/path/to/trusted/browser` after the app executable.
The browser must already be installed. The checker uses the actual emitted shell tool with a new
isolated home/profile, no inherited credentials and a synthetic local HTML document. The fixture
uses a script to render a heading that is not present as contiguous text in the HTML, refuses an
external target, detects a synthetic script exception and rejects a blank page. A strict content
security policy blocks external resources in the fixture. Browser background networking is not
an enforced network sandbox. No private page or account is used. The real browser subprocess is
bounded by the tool's 45-second limit and the checker's 65-second limit.

A successful receipt includes `page-check` in direct, the browser executable SHA-256 and the four
browser cases. Missing browser, timeout or missing expected output is failure, never a stand-in
fallback. The `ci-status` and `sandbox-run` dependencies are still simulated.

The workflow now proposes testing the published v0.6.25 assets pinned to their exact SHA-256 on
Linux x64, Windows x64, macOS arm64 and macOS x86_64. The actual hosted result is pending. The
published package's Bash and PowerShell page-check source blobs match main 0.6.26 and the current
0.6.27 candidate. This is shell-tool acceptance; it does not establish an installed GUI or live AI
with Auto-run. Keep the page-check ledger row open until the actual checks pass.

Initial exact v0.6.25 trial [53239603001](https://github.com/Ag3nt47/consilium-ai/actions/runs/53239603001) passed on Linux and Windows but failed on Apple Silicon with page-check exit 2. The independent retry [53244334817](https://github.com/Ag3nt47/consilium-ai/actions/runs/53244334817) reproduced that failure; the Intel trial still requires a result. The checker now keeps fixed failure categories and, on a failed positive macOS case, separately attempts the same isolated headless browser on the synthetic page. Reports contain only exit state, a rendered-heading boolean and known categories, not raw browser output, profiles or paths. That diagnostic does not override the installed script result or confer acceptance. The cause of the observed macOS failure remains unverified.

The [third attempt 53244797058](https://github.com/Ag3nt47/consilium-ai/actions/runs/53244797058) passed Linux and Windows with real Chrome. Apple Silicon job 164888173708 and Intel job 164888173742 both failed the emitted script's positive case. The independent Chrome launch returned exit 2 despite producing the intended heading. This is not sufficient for a pass: the upstream [headless command handler](https://chromium.googlesource.com/chromium/src.git/+/main/components/headless/command_handler/headless_command_handler.cc) can emit DOM while reporting a failed or timed-out page load.

To isolate the failure without weakening the emitted tool, the diagnostic reruns the same synthetic local page with fresh profiles: baseline, a longer virtual-time budget, a bounded real-time capture, load-only, and mock keychain with the baseline budget. [Chrome's headless command reference](https://developer.chrome.com/docs/automation-and-testing/headless-cli) distinguishes wall-time capture from virtual time. The checker emits only browser version, fixed mode, exit state, rendered-heading boolean and known error categories. The original installed case still fails even if an alternate diagnostic succeeds; no flag change is made to the shipped tool and no additional row is promoted. The actual cause and any candidate fix require hosted evidence.
