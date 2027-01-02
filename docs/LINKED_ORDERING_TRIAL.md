# Crossed messages on two Linux desktops

Two installed copies of **0.6.22** reported a complete sync while displaying
the same two messages in opposite orders. Each put its own message first.
The disagreement survived restarting both apps. This reproduced the
positive-timestamp case behind [#534](https://github.com/Ag3nt47/consilium-ai/pull/534).

## Reproduction

Use two disposable profiles on the same Linux host, with one desktop per
display and an isolated loopback network. The owner (Amber) and mirror (Blue)
share an existing conversation. Both copies use the published x86-64 DEB,
have no council members and use synthetic link records. Two TCP relays carry
the app's authenticated frames. Only one relay forwards traffic at a time.
This setup skips physical adapters, discovery and pairing.

1. Disable the working route and keep the alternate closed.
2. Send a unique message in each window. Before reconnecting, confirm each
   message appears once locally, once in that sender's outbox and nowhere in
   the opposite conversation journal.
3. Enable the other route. Wait for both queues to empty. Compare displayed
   order, original event times and the saved copies. Repeat with the opposite
   desktop sending first.
4. Restart both copies with the same profiles. Compare the events again.

The table uses milliseconds relative to the first local send in each round.
Each stored message appeared exactly once on each side. Times come from the
four message records per conversation, on one host clock.

| Round | First authored | Second authored | Amber received | Blue received | Amber displayed | Blue displayed |
|---|---|---|---|---|---|---|
| Owner first | A1 at 0 | B1 at 2,525 | B1 at 21,414 | A1 at 21,411 | A1 then B1 | B1 then A1 |
| Mirror first | B2 at 0 | A2 at 6,910 | B2 at 16,051 | A2 at 16,054 | A2 then B2 | B2 then A2 |

Both windows showed **Sync complete** during the first reconnect. After
restart, the four records in each profile matched their pre-restart copies
and both outboxes emptied again.

## Source and verification

On `ff92cd6`, the live message and mirror reply payloads omitted journal
time. Receivers saved arrival time. Matching source identities on a later
repair page prevented duplicates but left those times in place. The Rust
transcript sorter and the browser's `orderConversationEvents` and
`mergeConversationEvents` reproduced the disagreement on the saved events.
Substituting the original times in memory before the first merge gave
**A1, B1, B2, A2** on both sides. A later merge on existing IDs did not.

The forward fix carries the optional `journal_time_v1` on live sends, mirror
retries and first-share history. Each receiver stores the original positive
time in the initial journal write for ordinary chat. Authenticated runner
receipts relayed to the owner use the owner's local time because dispatch
recovery compares it with startup time. A fast runner clock could otherwise
block a retry after restart. Local sequence numbers still track arrival.
The regular repair page continues to use its existing `ts` field. Missing,
zero, invalid and more than one day future times on the new path fall back
to local arrival time. Older readers can ignore the extra field.

Run the native checks in `src-tauri` and repeat the installed trial on two
updated builds. The expected displayed order is the same on both computers
before and after restart, with one copy of each message.

```sh
cargo test --lib crossed_offline_messages
cargo test --lib missing_and_invalid_journal_times
cargo test --lib earlier_messages_arrive_once
cargo test --lib a_linked_human_source_is_durable
cargo test --lib replay_recovers_an_authenticated_receipt
```

An isolated Linux harness exercised the wire types, live send and receive
paths, a retry, both observed timestamp pairs, duplicate handling, the old
reader and real journal writes and reloads. A separate receipt fixture used a
runner clock 60 seconds ahead, an interrupted write acknowledgement and a
retry after restart. The owner saved a local receipt time and recovered the
same event without a second relay. The chat checks used in-memory mirror state,
a test relay and history replay in place of the full page exchange. Full
native CI and the updated two-window run remain open. No existing entries
were rewritten. Previously accepted arrival times, zero-time source anchors,
unreliable clocks and full ordering repair across mixed versions remain open.
