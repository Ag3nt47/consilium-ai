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

The workflow itself was not changed: which machine signs and builds a release is the owner's decision, and the check on an Intel Mac cannot be done here. Verification, signing and the way back to the old version stay as they are in every approach.

## Not measured yet

The times on a computer (loading, installing, restarting) are recorded from the first update after the switch is turned on. No installed app has gone through one yet, so there are no figures for Windows, macOS or Linux here.
