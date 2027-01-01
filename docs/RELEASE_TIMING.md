# Release and update times

Control Room → **Release and update times** (`?releasetimes=1` in the browser demo), or:

```
node scripts/release-timing.mjs --runs 20
```

Both read GitHub's own records of the Release workflow with your GitHub login and change nothing there. With the switch on, the app also notes on this computer when each update began to load, was loaded, stood ready, was started and first ran.

## What the last 20 releases show

Read on 2026-12-30, versions 0.3.97 to 0.5.13. Middle values; the number of runs is in brackets.

| Built on | Queue | Whole job | Build with the cache reused | Build with the cache rebuilt |
|---|---:|---:|---:|---:|
| macOS, `macos-26-intel` | 9 s | 1 h 8 min (6) | 47 min (3) | 1 h 12 min (3) |
| macOS, `macos-15-intel` | 3 s | 38 min (13) | 36 min (13) | none seen |
| macOS, `macos-26` (Apple silicon) | 10 s | 30 min (1) | none seen | 29 min (1) |
| Windows | 2 s | 14 min (20) | 12 min (18) | 27 min (2) |
| Linux | 6 s | 9 min (20) | 8 min (20) | none seen |

- macOS was the last to finish in every whole run. The other installers stood ready 28 minutes before it and waited to be published with it.
- Waiting for a runner costs seconds. Version 0.5.13 waited 43 minutes because release runs go one after another and 0.5.12 was still being built.

## What each approach would bring

| Approach | Measured | Judgement |
|---|---|---|
| Build the platforms side by side | Done already: the whole run is as long as macOS alone | Keep |
| Reuse the build cache | Done already. Reused, macOS is 25 minutes faster and Windows 15 | Keep. A change of the lock file or of Rust costs one slow release |
| Build the macOS bundle on Apple silicon | 29 min without a cache, against 1 h 12 min on `macos-26-intel` | The largest gain, from one run. The Intel half would then be made on Apple silicon, so the finished bundle has to be started once on an Intel Mac before it is published |
| Go back to `macos-15-intel` | 36 min, against 47 | A smaller gain, on an older image |
| Publish each platform when it is ready | Windows and Linux 28 minutes earlier | Not advised: the updater expects one release with all files, and a macOS build that fails would leave half a release |
| Let a newer version end the older run | Up to 43 minutes when two follow each other | Not advised: the older version may be half published |

## Universal macOS installer

The Release workflow builds the universal DMG on `macos-26` (Apple silicon) alongside Windows and Linux. The Apple silicon runner and a separate `macos-26-intel` runner both mount the same disk image read-only and copy the app to a temporary folder. Each checks for both `arm64` and `x86_64` slices, checks the version against the prepared commit and requires an onscreen window owned by the launched process within 30 seconds. The temporary profile has no council members and automatic updates are off.

The Intel job checks out the exact source commit and downloads the producing build’s named artifact from the same workflow run. Preview builds reuse their existing artifact. For a draft release, the additional Actions artifact contains only `Consilium-macOS.dmg` and has one day of retention. Anyone with access to the run’s artifacts can download it. A retry of just the Intel check uses the original build’s artifact name. If it has expired, rerun the whole workflow to produce a fresh set of installers.

The Intel job compares the downloaded DMG’s SHA-256 with the build’s digest before mounting it. Publication checks that both jobs verified the digest GitHub reports for the draft’s fixed-name macOS asset. All three platforms must pass before the release is published. A missing Intel runner, failed launch or digest mismatch keeps the release unpublished. Manual draft-only runs stay drafts. Signing and rollback are unchanged.

The figures above predate the new verification job. [Release 0.6.21](RELEASE_BUILD_TIMING.md) now supplies a full published workflow with Intel verification; this one observation is not a typical speedup estimate.

## Not measured yet

[An installed portable Linux trial](INSTALLED_UPDATE_TRIAL.md) updated 0.6.4 to 0.6.22 from a locally staged verified payload in 19.093 s, including native executable replacement and frontend confirmation. The complete telemetry record still requires actual source verification, discovery and download. Windows and macOS installed update times remain unmeasured.

## Read the installer checks

The panel and CLI list the Apple silicon and Intel verification steps separately when GitHub reports them. The Apple silicon check is part of the Mac build. The Intel job waits for all three builds and includes setup, download and verification. **After builds** measures from the last platform finishing to the end of the Intel job, including the wait for a runner. Adding these columns together would count some work twice.

For a retry, a missing platform timestamp or an inconsistent clock, the panel leaves the overall delay unknown. A preview can share a commit with a public release. It keeps its run ID and does not count toward published verification delays unless its own publish job succeeded. These measurements come from workflow jobs and cannot confirm an update installed on a user's computer.

## Update check coordination and quota recovery

Automatic, manual and peer-requested update checks share in-flight requests when their reporting policies match. A manual check behind an automatic one waits for its result, re-verifies the configured repository and checks explicitly. This preserves the manual report of an unpublished version or an error without racing to overwrite the metadata, and the old source's activity indicator ends when its repository changes.

A GitHub rate-limit response uses Retry-After or the exhausted primary quota's reset time (up to 24 hours, with a five-minute fallback for missing or invalid hints). During that time the updater suppresses both release and source-version metadata requests, including manual retries, and retains the outstanding expectation. A valid cached installer can still be staged after repository verification. The cooldown is isolated to the configured repository and stored locally when possible. It also works in memory when storage is unavailable. These are synthetic response and scheduling tests, not measurements of installed app update latency.
