# Installed Linux update trial — 2027-01-01

A disposable Linux X11 profile was used for an actual native portable executable update, with no Council members, no personal repository login, and automatic installation disabled. The starting executable came from the cached `0.6.4` Debian package (SHA-256 `cc0acc301190eb4745dc4ed03ed3ff32a059b28aaaccb77487e052bbb5b9b436`). The replacement came from the verified [0.6.22 Linux installer](https://github.com/Ag3nt47/consilium-ai/releases/tag/v0.6.22) (DEB SHA-256 `65c85a3aceb12ce8c107fc75acc80da505465ad07e70f46b7d419cb37d822a50`).

## Procedure and observations

1. Extract both packages into disposable directories. Copy the old native executable to the test application's writable executable path. Use an isolated `HOME`, XDG paths and Consilium profile. Start the old installed app and create a synthetic conversation.
2. Stage the already-verified replacement in the profile's `update/next/consilium`, with `update/next/VERSION` equal to `0.6.22`. Turn on release-time recording. The native UI displays **Update now · 0.6.22**. Click the update control once; record wall-clock epoch milliseconds immediately before the click.
3. Observe the native `update/install.log` and wait for the replacement's actual window. Confirm the new app's displayed version and the existing conversation, compare the executable hash, and inspect the staging and recovery directories.

| Event | Epoch milliseconds | Interval |
| --- | ---: | ---: |
| Update click | 1798822552945 | — |
| Native Linux installer: executable replaced | 1798822561208 | 8.263 s from click |
| Native Linux installer: frontend confirmed | 1798822572038 | 10.830 s from replacement |
| Total | | **19.093 s** |

Both native records carried the same transaction ID. The relaunched app displayed 0.6.22, retained the original conversation and displayed the update-and-restart note. The executable SHA-256 was `4700e2a2b81e2bff6c156e653b76bec48d8a85510e08929818ec661e49629e98`. The staged directory and backup were cleared after confirmation. No real account or external device was used.

This is one installed portable Linux update, not a network timing benchmark. No GitHub source verification, release discovery, or download was attempted; the verified payload was staged locally. Accordingly the app did not produce a complete `release-times.json` record: the required began/loaded/staged observations were absent. Windows and macOS installation/relaunch, a genuine authenticated source and its download/polling timing remain open. The workflow-level measurements for both Mac architectures are separate in [Release build timing](RELEASE_BUILD_TIMING.md).
