# Release timing on Apple silicon and Intel

[Document 2](UPGRADE_STATUS.md#document-2-2nd-consilium-updatedocx) calls for a measurement of an actual release on both architectures. In [release run 53108004247](https://github.com/Ag3nt47/consilium-ai/actions/runs/53108004247), both runners opened a visible Consilium window. The [publish job](https://github.com/Ag3nt47/consilium-ai/actions/runs/53108004247/job/164470091224) recorded matching installer digests and published [v0.6.21](https://github.com/Ag3nt47/consilium-ai/releases/tag/v0.6.21) from commit `424a27f`.

## Observed times

The universal Mac build finished about **14 min 48 s after Windows**, the next to finish. The Intel job finished about **1 min 43 s after the Mac build**, including the gap before the job started. Apple silicon verification ran inside the Mac build.

| Job | First log entry (UTC) | Last log entry (UTC) | Elapsed |
| --- | --- | --- | --- |
| [Linux](https://github.com/Ag3nt47/consilium-ai/actions/runs/53108004247/job/164455466710) | 07:38:40.844 | 08:01:54.709 | 23 min 14 s |
| [Windows](https://github.com/Ag3nt47/consilium-ai/actions/runs/53108004247/job/164455466637) | 07:38:36.596 | 08:07:49.294 | 29 min 13 s |
| [Apple silicon build](https://github.com/Ag3nt47/consilium-ai/actions/runs/53108004247/job/164455466664) | 07:38:36.157 | 08:22:37.751 | 44 min 02 s |
| [Intel verification](https://github.com/Ag3nt47/consilium-ai/actions/runs/53108004247/job/164469544316) | 08:22:48.867 | 08:24:20.344 | 1 min 31 s |

On 2027-01-01, the interval from the verification step's first command to the visible-window confirmation was **12.3 s on arm64** (08:21:47.764 to 08:22:00.062 UTC) and **60.3 s on x86_64** (08:23:14.054 to 08:24:14.319 UTC). Those intervals include installer checks. The table uses log boundaries, so GitHub job timestamps in the [panel and CLI](RELEASE_TIMING.md) can differ slightly.

This single run cannot establish a typical speedup. The [installed portable Linux update trial](INSTALLED_UPDATE_TRIAL.md) measured native replacement and relaunch separately. Authentic download timing, and Windows/macOS installation and relaunch times, remain open.

## When a comparison is possible

The panel and CLI compare completion times only on a first attempt with one successful timed build each for macOS, Windows and Linux. Missing, duplicate or reversed build records can change which installer appears to finish last. In those cases, the build span, finishing order, gap between the last two builds and delay from builds to Intel verification stay unknown. Individual job and check durations and the overall time to publication remain available when their own timestamps permit.

Run `node --test tests/release-timing.test.mjs` to check complete and incomplete records offline.

## Exact package verification before publication

The 0.6.24 automatic release passed its two native Mac installation/window checks, but the
Windows installer and Linux package version checks were restricted to preview builds. The
named Windows and Linux assets had GitHub digests, not receipts from the installer checks.

The proposed next release gate runs the existing Windows silent-install ProductVersion and
Linux DEB installed-executable checks for every actual release as well as previews. The
AppImage entry point and extracted RPM also report the exact app version. Each check records
the tested package's SHA-256 only after the successful version check and confirms the bytes
did not change during verification. Publication requires those receipts, both existing Mac
receipts, and digest equality for the named and versioned Windows/Linux aliases. A missing,
duplicated, empty, changed or unverified required asset cannot pass. The additional
Windows/Linux window-launch and Fedora install/window checks remain preview-only; MSI
installation is not established by the NSIS check.

The local regression uses the real Bash publication gate, jq, hashing and disposable
stand-ins for installer commands. The Windows step was also run through PowerShell 7.7.1
with synthetic installer and version-resource commands, checking success, installer failure,
wrong installed version and package mutation. No release is contacted or published by the test. Against
the previous gate, a missing verification receipt or a different digest still permitted
`release edit`. The corrected gate refused it. The source-level tests do not establish the
new automatic native runner results or their timings. Record the actual successful release
before claiming installed-version verification across platforms.
