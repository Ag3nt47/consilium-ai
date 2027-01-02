# Compare shared audit records between linked computers

Use the **Audit log** to check whether another computer has the same requests and decisions in a shared chat. This is a manual, read-only comparison of the history currently loaded in each window. Wait for older messages to finish loading on both computers.

1. On the receiving computer, open the shared chat and choose **Audit log → Compare linked audit records**.
2. Select the computer that sent the messages, then choose **Create receipt**. Copy the generated text and transfer it privately to that computer.
3. On the sending computer, open the same chat, choose the receiving computer, paste the text into the receipt field and choose **Compare locally**.
4. To check messages going the other way, repeat with the computers reversed.

## Read the result

The unit of comparison is one source message, even when it contains several requests. Numbers beginning with `#` refer to the sender’s local journal entries. Up to ten numbers appear in each list.

| Result | Meaning |
| --- | --- |
| Matching messages | The source ID, sender and full message text match for a request, council proposal, human approval, denial, free-form response or AI withdrawal. |
| Proof details matched | For a completed cloud review, the decision, reviewer, invitation, source message, item index, type, sender and digest agree. For automatic approvals, the ordered list of original request IDs and indices agrees. The rewritten wording and added quotes are excluded. |
| Older receipt | Versions 1 and 2 can miss free-form responses, withdrawals and approvals or denials with different capitalization. Version 1 also checks proof IDs and types only. Its proof matches appear separately because opposite decisions could have the same ID. |
| Changed | The same source ID has a different fingerprint or a different record type. |
| Missing there | A local audit message or proof note has no corresponding ID in the receipt. |
| Only there | The receipt includes an audit record absent from the sender’s loaded history. |

New receipts use version 3. Update both computers before exchanging them. An updated computer can also read older receipts and shows a warning about their coverage. To check an old comparison again, create a fresh receipt.

Version 3 recognizes a human decision on the first nonblank line and an AI withdrawal on its own line, regardless of capitalization. The audit log shows the request named by a response. The receipt compares the entire response, including the answer. A withdrawal entry records what the AI wrote. It does not establish that a pending request was closed.

A gap may reflect a delayed sync, a deletion, a note that was never shared, or history still loading. Check the two chat histories and try a fresh receipt after syncing. The comparison never sends messages, edits logs, runs commands or repeats approvals. Pasted receipts are unauthenticated snapshots and cannot establish delivery, grant permission or change sync status.

## Privacy and limits

Only records from the selected source computer and open chat enter the receipt. It contains fresh salted SHA-256 fingerprints of source IDs, audit-message content or the shared proof details listed above, plus the computer pair and direction in fingerprint form. Ordinary shared messages contribute ID fingerprints only, so the comparison can recognize the same conversation even when no audit message arrived. Local-only status notes, errors and file contents stay out. A receipt reveals record counts and can allow someone who already knows an event ID to check guesses about that message. Treat it as private.

The check requires at least one shared source ID and accepts up to 4,096 records in each direction. It rejects larger snapshots, duplicate IDs, a different computer pair or direction, and invalid receipt data. It cannot detect omitted records in both snapshots. Closing the comparison or the drawer clears its receipt fields. Copies made outside the app, including clipboard history, remain under your control.

Run `node --test tests/audit-receipts.test.mjs` to exercise the comparison with sample histories. Fixtures cover a reversed decision, edited answer, removed withdrawal, changed reviewer, changed source or index, foreign references and both older receipt formats. Two physical computers and automatic reconciliation remain untested.

## Recovered source messages

History repair can restore a message to its original computer under a new local
journal ID while retaining the canonical `ev:<origin>/<event>` identity (see
`store.rs`'s `import_once_at_with_trigger` and the page import in
`chat_reconcile.rs`). The comparison uses that original identity for restored
messages from this computer, not the new journal ID. Imported proof notes and
messages from other computers remain excluded from the sending-side snapshot.
The receipt version and proof coverage are unchanged; duplicate source IDs are
still refused. This is a comparison only, not authority to replay a decision.

On main `12918e7e`, two new synthetic history tests failed: a restored response
was refused with “No source IDs overlap”; with a shared ordinary anchor, an
identical restored approval instead counted as **Only there 1**, not **Matching
messages 1**. Both cases pass with the correction. The tests also detect edited
response text by its new local sequence number, reject an original plus restored
duplicate, exclude foreign origins, other chats and imported proof notes, and
check the reverse direction. Run from the source checkout:

```sh
node --test tests/audit-receipts.test.mjs tests/audit-playback.test.mjs tests/upgrade-progress.test.mjs
```

On Linux with Node 24.24.0, 25 checks passed, zero failed or skipped. These
are synthetic snapshots through the production comparison module, not an
installed-app or native history-repair trial.

### Older imports and phone messages

Older chat histories can contain a linked message with only a computer name
in `via`. Its journal ID belongs to the receiving copy. The comparison now
excludes such entries from the sender’s snapshot so they cannot create
false missing messages or establish an overlap between chats.

A human message received locally through Signal, Telegram, Discord or Matrix
still counts when the listener saved its routing context. A computer may have
the same name as a bridge. If an older phone message has only that name and
no routing context or original source ID, the comparison skips it. A linked
source ID takes precedence over the bridge name. Routing details stay out of
the receipt. Compare the original histories directly for ambiguous entries.

### Remaining installed acceptance

Use two disposable profiles on two updated physical desktops, no council members,
personal accounts or automatic installations. Share a fresh chat between them.
Take an offline backup of the fixture mirror profile before the messages are
sent. Send an ordinary anchor and a harmless `Response to request: Which color?`
with a second line `Cobalt.` from the mirror; send a `Denied: compare the copies` message
from the owner. Wait for the exact messages to appear once in both histories.
Exchange receipts as above in *both* directions; each should report one matching
audit message and zero changed, missing and only-there records. Keep raw receipts
and journal contents private. Record the build IDs and aggregate counts.

To exercise the recovery case, after the owner has received the response and
both queues have drained, stop only the fixture mirror, restore the earlier backup to the
fixture profile and reopen. Wait for owner history reconciliation. Verify that
the restored response has a new journal ID but the original mirror source ID;
if it does not, the recovery condition was not exercised. Repeat the receipt
exchange and expect the same counts. Check both histories and queues before and
after comparing: no new messages, approvals, commands or queued packets should
be caused by the comparison. Never roll back a real user profile for this trial.

For the rest of the Document 6 row, repeat the searches and copy comparison in
[the two-desktop trial](LINKED_DESKTOP_TRIAL.md#linked-project-search) on those
updated physical desktops, including a delayed acknowledgement. Inspect only
those disposable queue files for absence of new search text/excerpts while
ordinary chat remains durable. Automatic audit reconciliation still needs an
implementation and a live trial; a matching manual receipt does not prove it.
