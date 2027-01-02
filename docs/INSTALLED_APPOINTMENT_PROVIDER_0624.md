# Installed appointment provider: pinned release 0.6.24

**Status:** partial, Document 7 Provider integration (🟡). No ledger promotion.
This is a package endpoint trial, not an installed Aurelia HUD trial or a signed
Tool Center readiness claim.

## Actual Debian package evidence (2027-01-01)

GitHub release [v0.6.24](https://github.com/Ag3nt47/consilium-ai/releases/tag/v0.6.24)
targets `6b89a5a318a773665b959ebd6fb4d6cc1f54bfdf`. Its completed publication
[workflow 53175196053](https://github.com/Ag3nt47/consilium-ai/actions/runs/53175196053)
listed the official asset digests. Downloaded the named Debian asset over HTTPS,
checked SHA-256 against the published asset metadata, and extracted the package
into a disposable local directory. No system install or existing user profile was modified.

| Check | Observed result |
|---|---|
| `Consilium-Linux-amd64.deb` SHA-256 | `770178878151d2c7d17b15f7ef5dd45b26201c791b433f1436070bd56ea37f75` |
| dpkg package metadata | consilium, 0.6.24 |
| extracted executable SHA-256 | `16a8ea0e2f0d494dd1532b2131de85c11c8dfcd82e88de6ff1ca979c7380b0e1` |
| executable's `--version` | consilium 0.6.24 |
| exact expanded provider probe (three child processes) | exit 0 |
| isolated HOME/XDG/CONSILIUM_DATA files after probe | none |

The probe was the expanded, source-matched script from the dependent 0.6.26
candidate [#900](https://github.com/Ag3nt47/consilium-ai/pull/900), blob
`23a00548dbb48cca82f7ae92235c3354cb96f725`. It exercised synthetic appointment
denial, expired and edited records, the three expected cards, byte-equivalent
JSON retry, EOF, abrupt loss of only its disposable child, refusal of the
lost grant and destination-only reroute, and a fresh grant after reconnect.
It passed; no credentials, appointment records belonging to a real person,
model, network provider, or actual device pairing were used. The probe also
requires zero stderr bytes from each child.

All six production provider modules had the same Git blob IDs in the
published tag v0.6.24, exact repaired main 8c0c26dc, and candidate c8a5229d:

| Path under src-tauri/src | Git blob |
|---|---|
| aurelia_wire.rs | b6f9c3d1c40ece1ff04c1ad6b4d9c0bc9eec8710 |
| aurelia_wire/stdio.rs | 238f09f34e2e4266959c1ed3afda01fa10974414 |
| aurelia_wire/approval.rs | ff5c8da953beb08b104e89bbf5374357f750af2b |
| aurelia_wire/replay.rs | 34d12bcb5bc4790532660056a83a80e3bea9bf3b |
| aurelia_wire/result.rs | 8ad369fd26a208604e904b4f29138f13b623cb29 |
| aurelia_wire/digest.rs | 1352cdbec3bebf3c6f03dd1641a800f071f8a5d8 |

The ten source-level expanded probe tests printed passing results. The separate
installed skill check was started, but the execution host disconnected before
its result was received. It is not counted as passing.

## Repeatable hosted check

Extend the existing installed-skills workflow rather than create a new
publication or change the current release pipeline. The workflow downloads the
three **published** 0.6.24 assets with the exact SHA-256 pins from the release:

- Linux DEB: the digest above.
- macOS universal DMG: `d09af696d108b668d18361d694b9657947e3a4c70250c58e96acb9729e19b859`.
- Windows Setup EXE: `e64383145aebb87dff3e1945f57db50258337f7b1573e043b4c94e247965a3f0`.

On disposable Linux, Apple Silicon, Intel Mac and Windows runners, install the
matching package, verify the installed executable version, run the synthetic
stdio provider checker from the checked-out source, and then run the original
installed tool checks. All jobs retain the existing read-only repository
permission and pinned actions; same-repository pull requests can run without a
main push, while forks cannot run this install job. Provider data points at
the runner's disposable temporary path. The initial hosted run [53213086161](https://github.com/Ag3nt47/consilium-ai/actions/runs/53213086161) passed all four jobs, including the installed executable-version checks, the earlier two-session provider probe and the packaged tool checks. The expanded three-session probe from #900 is now in main 0.6.26; the next integrated workflow run checks that version of the probe against the pinned 0.6.24 binaries. Repin the package assets only after the next exact
version is safely published.

**Still open:** hosted execution of the expanded three-session probe on all four platforms, the 0.6.25/0.6.26 packaged binaries in this provider trial, installed Aurelia provider selection and outage recovery, real HUD rendering and signed release/rollback acceptance. Do not mark the row complete from this endpoint proof alone.
