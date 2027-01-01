# Two installed Linux desktops on loopback

Two running copies of **0.6.22** exchanged project searches in both directions,
compared two projects and recovered a chat and a reply after two different
interruptions. The trial also found that PeerLink saved the searches and
returned passages in its disk queues.

## Setup

The executable and DEB matched both SHA-256 values in the
[installed model trial](INSTALLED_MODEL_TRIAL.md). Each process had its own
home, Consilium profile, project, clipboard and authenticated Xvfb display.
The two WebKitGTK windows ran the published application. Mouse and keyboard
input drove the controls. Both profiles had automatic installation disabled,
no council members and no personal accounts.

The test ran on one Linux x86-64 host in a network namespace with only the
loopback interface. The two synthetic peer records used a fresh shared key.
Blue started first and owned the fixed listener on port 8470. Amber dialed
through two independently switchable TCP relays to that listener. The relays
forwarded the app's sealed frames unchanged. Only one route forwarded traffic
at a time. This setup exercises the app's authenticated sessions and redial
logic. It skips pairing, discovery and physical adapters.

## Linked project search

To repeat, use a separate Git project named `project` on each side. Enable
**Search project files and notes** and **Search linked computers too**.
Share only that project on each desktop. Add another local notes folder with
sharing off. Include a second copy of the word `solarpike` there, alongside
`secretarium`, a word found nowhere else. In **Search project files**, enable
**Ask linked computers too**. Check the displayed source and the matching
request and response IDs in the disposable 0.6.22 profiles.

| Action | Observed in the installed window |
|---|---|
| Amber searched for `solarpike` | One result from Blue, `blue.md` lines 1–2. The unshared folder contributed no result. |
| Blue searched for `lunarpike` | One result from Amber, `amber.md` lines 1–2. |
| Blue searched for `secretarium` | Amber answered with zero matches. No unshared folder appeared in the response. |
| Amber searched for `octarine` | One passage from identical `common.md` files, marked “Same in 2 places” with the second source listed. |
| Amber searched for `tiewindow` | The two different `delta.md` texts had equal modification times. Both remained visible with their origins. |
| Amber chose **Compare copies** against Blue | Six indexed paths across the two projects. Two matched, two differed and one appeared only on each side. All four differences were listed. Blue's `changing.md` was one hour newer. The app marked `delta.md` as equal or missing timestamps. |

## Interrupted chat and mirror reply

Use a fresh marker per leg. Interrupt the active relay, send from the named
desktop and wait until the sender's saved outbox contains the marker and the
receiver's journal does not. After at least eight seconds, enable the alternate
route. Count exact message texts in all conversation journals on each side.
Check both saved outboxes again after seven seconds. Both copies stayed open.

All times below are seconds from the start of each interruption, measured
on the same host. Journal times come from message timestamps. Queue times
are observations from polling, with a requested interval of 50 ms.

| Leg | Sent | Queued | Alternate enabled | Filed remotely | Both queues empty |
|---|---:|---:|---:|---:|---:|
| Amber to Blue, first socket closed | 2.452 | 2.512 | 8.130 | 15.738 | 17.240 |
| Blue to Amber, reply in the mirror, forwarding stalled | 1.924 | 2.012 | 8.009 | 8.076 | 9.627 |

In the second leg the relay stopped forwarding in both directions while
keeping the socket open. Another connection attempt reached the stalled relay
4.228 seconds after the interruption began. The fixture closed the stalled
route when it enabled the alternate. Each window showed both messages. Each
journal contained one copy of each marker in the same conversation, with the
other desktop identified on the imported line. The seven-second rechecks
still showed one copy and empty queues.

The timings include forced downtime and scheduling delays. They do not
measure physical failover, the 60-second local filing watchdog or an app
restart. The [Windows–Mac trial](PEERLINK_PHYSICAL_TRIAL.md) and automatic
audit reconciliation remain open.

## Local environment audit

In Blue, **Settings → Tools and terminal → Local environment audit → Run
local audit** reported Linux x86-64, branch `main`, one tracked change,
seven tools found, two dependencies and one Ollama manifest. Git independently
reported the single modified file `blue.md`.

| Fixture | Audit result |
|---|---|
| `@scope/trial` requested `^1`, locked 1.2.3, installed 1.2.2 | Installed version differs |
| `alpha` requested `^3` in devDependencies, lock declaration `^2`, locked and installed 3.1.0 | Lockfile mismatch |
| Empty JSON manifest for `registry.local/library/test-ai:trial` | Listed by name while Ollama was unavailable |

All nine working files, including both ignored package metadata files, had
the same SHA-256 digests before and after the audit. Git still reported the
same single change. Installed Windows and macOS audits remain open.

## Search retention follow-up

In 0.6.22, the receiving profiles' `link/inbox.jsonl` files contained the
query and returned excerpts. The sender also saved unacknowledged packets
to `link/outbox.json`. The candidate excludes both library control types from
new disk queue writes. It keeps packet IDs for deduplication and uses the
in-memory queue for delivery and acknowledgements. A passage deliberately
put in a sent message follows normal chat storage rules.

Update both ends to protect new searches on both computers. On startup,
filtering skips older saved search packets without erasing the files.
A subsequent successful queue save omits them from the outbox. Normal
successful replay compaction omits them from the inbox and preserves
unfiled chat. A failed rewrite or a damaged inbox can leave old contents on
disk. The change makes no guarantee about erasure of previous copies.

Three native regression tests failed against the previous transport
(`ff92cd6`) and passed with the fix on Linux. The isolated harness used the
queue and replay code, authenticated frames and real files with test peer
setup and a collecting delivery handler. The cases cover
duplicate acknowledgements, retries across pairing changes, and recovery
of a chat from older mixed queues even when local filing fails. To run the
same tests against the complete app, run these commands in `src-tauri`.

```sh
cargo test --lib link::tests::linked_search
cargo test --lib link::tests::legacy_search_records
```

The installed test predates the fix. Repeat the searches on two updated
desktops and inspect their disposable queue files, including while an
acknowledgement is delayed. Keep raw logs, private keys and project text out
of public reports.
