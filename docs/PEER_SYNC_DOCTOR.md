# Peer sync doctor inbox checks

[Document 3](UPGRADE_STATUS.md#document-3-3rd-updatedocx) · Peer-sync freeze guard and repair doctor · 🔨 In progress · Codex

Run `npm run sync:check` to inspect the saved inbox. Use `npm run sync:check -- --json` for counts.
The doctor never rewrites the inbox. The repair command can launch the app, but it cannot fix a damaged complete line.

| Finding | Meaning | Next step |
|---|---|---|
| Malformed newline-terminated record | Invalid UTF-8 or JSON prevents startup compaction. The engine retains the inbox and can still replay other readable packets. The doctor reports a problem and exits with code 1. | Preserve the original inbox for recovery. Appending a packet leaves the damaged line in place. |
| Missing final newline | Startup replay stops before this record, even if its JSON parses. A write may still be underway. This warning alone leaves the exit code at 0. | Check again after writes finish. The next append can discard an unfinished tail. |

`inboxRecords` counts nonblank complete lines with valid UTF-8 and parseable JSON.
`invalidInboxRecords` includes malformed complete lines plus one if `interruptedInboxTail` is true.
Only the engine checks packet structure and deduplicates messages. See
[`inbox_snapshot` and `retain_inbox_snapshot`](../src-tauri/src/link.rs) and
[`drop_partial_line`](../src-tauri/src/saved.rs).

## Verification

The change to [peer-sync-doctor.mjs](../scripts/peer-sync-doctor.mjs) adds four regression cases in
[the doctor tests](../tests/peer-sync-doctor.test.mjs). All four failed on 0.6.22 at `61d59c6`.
With the fix, both doctor suites passed all 17 tests on Linux. Disposable inboxes covered mixed damage,
CRLF and blank lines, invalid UTF-8 and an unterminated JSON object. The checks preserved the bytes
and kept inbox contents out of reports.

```sh
node --test scripts/peer-sync-doctor.test.mjs tests/peer-sync-doctor.test.mjs
```

Hosted platform checks and an installed stalled-session recovery trial over a physical link remain open.
