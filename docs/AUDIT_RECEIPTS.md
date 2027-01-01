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
| Matching messages | The source ID, sender and full message text match for a request, council proposal, human approval or denial. |
| Proof IDs and types matched | A completed cloud review or auto-approval note has the same origin ID and type. The receiving computer rewrites these notes, so the decision and wording are outside this check. |
| Changed | The same source ID has a different fingerprint or a different record type. |
| Missing there | A local audit message or proof note has no corresponding ID in the receipt. |
| Only there | The receipt includes an audit record absent from the sender’s loaded history. |

A gap may reflect a delayed sync, a deletion, a note that was never shared, or history still loading. Check the two chat histories and try a fresh receipt after syncing. The comparison never sends messages, edits logs, runs commands or repeats approvals. Pasted receipts are unauthenticated snapshots and cannot establish delivery, grant permission or change sync status.

## Privacy and limits

Only records from the selected source computer and open chat enter the receipt. It contains fresh salted SHA-256 fingerprints of source IDs, audit-message content or proof types, plus the computer pair and direction in fingerprint form. Ordinary shared messages contribute ID fingerprints only, so the comparison can recognize the same conversation even when no audit message arrived. Local-only status notes, errors and file contents stay out. A receipt reveals record counts and can allow someone who already knows an event ID to check guesses about that message. Treat it as private.

The check requires at least one shared source ID and accepts up to 4,096 records in each direction. It rejects larger snapshots, duplicate IDs, a different computer pair or direction, and invalid receipt data. It cannot detect omitted records in both snapshots. Closing the comparison or the drawer clears its receipt fields. Copies made outside the app, including clipboard history, remain under your control.

Run `node --test tests/audit-receipts.test.mjs` to exercise the comparison with sample histories. These tests do not exercise two physical computers.
