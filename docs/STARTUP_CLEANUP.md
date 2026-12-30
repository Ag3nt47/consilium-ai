# Cleanup at desktop startup

On Windows and Linux, the desktop checks its update folder when it starts. An interrupted, complete download is eligible after 24 hours if the current installation is at least as new. The temporary directory must have the expected name, installer, version and release receipt. The repository and payload digest must match. A pending installation or active download blocks this cleanup. Unknown files, partial downloads and rollback copies stay in place. macOS keeps its disk image cleanup.

## Developer builds

Run `node scripts/clean.mjs --watch-start --dry-run` from a trusted checkout and launch the desktop. The helper checks the version marker every two seconds. It detects launches even when the version stays the same. Very closely spaced launches can share one pass.

Remove `--dry-run` to enable removal. Keep the helper running, or start it from the account's sign-in items. Stop it with Ctrl+C or remove the sign-in item and sign out. The desktop never runs a checkout script itself.

The helper uses the same rules as `node scripts/clean.mjs --post-update`. It checks Git-ignored, untracked build and test outputs after one idle hour and recognized Cargo profiles after one idle day. It skips active builds and tests. It leaves chats, checkouts, saved projects and personal downloads alone. An interrupted pass can be retried at the next launch.

To include external Cargo build folders, list their absolute paths in the profile's `clean-build-roots.json` under `targets`. Each entry should name the directory containing `.rustc_info.json` and the generated `debug` or `release` profile. Check candidates with `node scripts/clean.mjs --post-update --dry-run` first.
