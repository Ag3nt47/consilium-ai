# Peer sync doctor and stalled delivery

[Document 3](UPGRADE_STATUS.md#document-3-3rd-updatedocx) · Peer-sync freeze guard and repair doctor · 🟡 Partially verified · Codex

Run `npm run sync:check` to inspect the saved inbox. Use `npm run sync:check -- --json` for counts.
The doctor never rewrites the inbox. The repair command can launch the app, but it cannot fix a damaged complete line.

## A linked chat is missing a message

The receiving computer can acknowledge a packet before the chat write finishes. Check the receiver
even when the sender's queue is empty. Run the check again after the write has had time to finish.

| Finding | What the doctor observed |
|---|---|
| `filing pending` | `pendingFilingMarkers` counts unfinished write markers in the mirror checkpoint and complete records of its current journal. Several packets may wait behind one write. A normal write can briefly show up here. |
| `recent filing stall` | The last 8 KiB of `stall.log` contain a guard report from the last 30 seconds. `recentFilingStall` gives the time, durable packet count and action. A restart request alone cannot confirm recovery. The guard can report a stall before a marker exists. |
| `needs attention` | Check the reported problems first. If filing state cannot be read, its count is `null`. Preserve the checkpoint and journal together. |

Either warning alone leaves the exit code at 0. The doctor prints no marker IDs or raw log lines.
These checks do not trigger a restart or change repair permissions.

## Inbox checks

| Finding | Meaning | Next step |
|---|---|---|
| Malformed newline-terminated record | Invalid UTF-8 or JSON prevents startup compaction. The engine retains the inbox and can still replay other readable packets. The doctor reports a problem and exits with code 1. | Preserve the original inbox for recovery. Appending a packet leaves the damaged line in place. |
| Missing final newline | Startup replay stops before this record, even if its JSON parses. A write may still be underway. This warning alone leaves the exit code at 0. | Check again after writes finish. The next append can discard an unfinished tail. |

`inboxRecords` counts nonblank complete lines with valid UTF-8 and parseable JSON.
`invalidInboxRecords` includes malformed complete lines plus one if `interruptedInboxTail` is true.
Only the engine checks packet structure and deduplicates messages. See
[`inbox_snapshot` and `retain_inbox_snapshot`](../src-tauri/src/link.rs) and
[`drop_partial_line`](../src-tauri/src/saved.rs).

## Earlier inbox verification

The change to [peer-sync-doctor.mjs](../scripts/peer-sync-doctor.mjs) adds four regression cases in
[the doctor tests](../tests/peer-sync-doctor.test.mjs). All four failed on 0.6.22 at `61d59c6`.
With the fix, both doctor suites passed all 17 tests on Linux. Disposable inboxes covered mixed damage,
CRLF and blank lines, invalid UTF-8 and an unterminated JSON object. The checks preserved the bytes
and kept inbox contents out of reports.

```sh
node --test scripts/peer-sync-doctor.test.mjs tests/peer-sync-doctor.test.mjs
```

## Installed Linux trials on January 1, 2027

Each trial used two isolated desktop sessions on one host, disposable synthetic peer records and
loopback transport. No accounts or physical devices were paired. After confirming a baseline
message, hold the receiver's matching chat `.append.lock` with `flock` in the disposable profile.
Send two distinct messages. Compare the durable inbox, the mirrored chat, the guard and the doctor.
Release the lock after the guard attempts recovery. Check message order and counts again.

* **0.6.24** — Both installed binaries reported 0.6.24. The amd64 package SHA-256 matched the
  [published release](https://github.com/Ag3nt47/consilium-ai/releases/tag/v0.6.24)
  (`770178878151d2c7d17b15f7ef5dd45b26201c791b433f1436070bd56ea37f75`).
  An earlier setup exited with SIGKILL before baseline for an unknown reason. The repeat used
  fresh profiles and staggered startup. With both messages in the receiver's inbox, neither was
  visible in its chat. Both sampled outboxes were empty. The original doctor said `ready`.
  The changed doctor showed one pending marker, then a recent restart request. The guard
  recorded six durable packets and 71,382 ms of delay. The receiver exited. Its helper reported
  another GUI owned the profile and failed to relaunch. A later check found the profile free.
  The original holder is unknown. After explicit reopening both messages appeared once in order
  and a subsequent message arrived once.
* **0.6.22** — The guard reported six packets and 61,104 ms. A replacement process started
  automatically. Both messages filed once in order after lock release. A second hold during
  cooldown produced a report of 13 packets with zero saved markers. No second restart occurred.
  After release the waiting message filed once and the recent warning expired.

## Candidate verification and limits

[The shared Linux and macOS helper](../src-tauri/src/unix_handoff.rs) waits up to two seconds for a busy profile
after it confirms the previous process exited on a watchdog restart. This applies to other
watchdog stalls too. It checks cancellation, stops on probe errors and keeps the final ownership
check. Manual restarts, updates and the Windows helper retain their existing paths.

In an isolated Linux harness a controlled child exited while a real profile lock stayed held
for 300 ms. The handoff on `6b89a5a` returned early. The patched handoff waited and passed.
The harness used the repository handoff, receipt and profile modules with a stand-in for storage
and no app dispatch. It cannot establish which process held the installed profile.
Run the doctor suites above and, from `src-tauri`, run
`cargo test --locked --lib unix_handoff::tests::stalled_restart` for the lock and cancellation cases.

Both installed versions predate the Rust change. Repeat with a patched installer, confirm automatic
relaunch and single delivery, then verify recovery on a physical link. Hosted platform checks remain open.
