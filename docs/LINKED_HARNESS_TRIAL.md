# Starting a local harness from a linked chat

**Verification on two linked computers is pending.** The [Linux trial](https://github.com/Ag3nt47/consilium-ai/actions/runs/53287491466/job/165024156018) on January 2, 2027 used the published 0.6.26 DEB and two isolated profiles on one hosted Ubuntu 24.04 machine. It exercised #771 with real PeerLink traffic over loopback and a scripted chat-only pilot. No personal data, accounts or device pairing were involved.

Both **Chat files** and a **default project** passed. Each trial verified the dialog's destination, pilot and access, then ran the harness once. The owner check, linked check with `--require-reply` and final owner check passed. Each new chat had one request and one reply. The unsent draft stayed in the mirror, the source journals and switches stayed unchanged, and neither source gained an approval request. The test did not exercise a changed destination or access level while queued.

The [workflow](../.github/workflows/linux-linked-harness.yml) verifies the tag commit, package digest and installed executable, then runs the [desktop trial](../scripts/linux-linked-harness.py) with only loopback available. It tests the pinned release. To check two computers, use the steps below with two installed copies already linked, called A (original chat) and B (mirror and new local run).

The checker is read-only and offline. Running a harness in the installed app is a separate action. It creates a chat and may use a model or sync messages under the existing settings. Use isolated test profiles with an available chat-only pilot, synthetic notes and a harmless harness. Leave permissions and approvals unchanged. Stop if any step would require more access or prompt for credentials.

## Locate a trial chat locally

Use a trusted copy of `scripts/linked-harness-check.mjs` and Node.js 22 or later on each computer. It has no package dependencies. Run the commands below from the checkout. Replace the quoted placeholders with local values. PROFILE is the app data directory containing `conversations`.

| Platform | Usual profile |
|---|---|
| Windows | `%APPDATA%\io.github.ag3nt47.consilium` |
| macOS | `~/Library/Application Support/io.github.ag3nt47.consilium` |
| Linux | `$XDG_DATA_HOME/io.github.ag3nt47.consilium` or `~/.local/share/io.github.ag3nt47.consilium` |

For a separate test profile use its actual location, including any `CONSILIUM_DATA` override. Enter the absolute folder path. In the test profile’s `conversations` folder, identify the new pair of files by creation time and the title in the small `.json` file. The common filename before `.json` and `.jsonl` is the local chat ID. The mirrored copy has a `mirrored_at` value. The new run starts as **Local harness**. Use a fresh trial if an ID is ambiguous. Keep IDs, paths, files and screenshots private.

## Run one trial

1. Record each app’s version and OS. On A, open a new local chat. Send one message to a test pilot, for example `LH771-OWNER. Reply with OK only. No tools.` Wait for that message to appear on B in the linked chat. Leave both copies of the original chat otherwise untouched.
2. On A run the owner check. It returns a trial code beginning with `LH771-RUN-`, derived from the original message ID. Use only the code on B.

   ```sh
   node scripts/linked-harness-check.mjs owner "PROFILE" "OWNER_ID"
   ```

3. On B, note the mirrored chat’s switches and approvals. Leave a harmless unsent draft containing `LH771-DRAFT` in the message box. Open **Harnesses** in the mirror and choose a simple custom harness that only replies with OK. Choose an already available chat-only pilot. Confirm the dialog says another computer owns the chat, displays B’s pilot access, and shows B’s expected default project or **Chat files**. Stop if anything differs.
4. In the harness task field put the trial code from A followed by `Reply with OK only. No tools.` Choose **Run in new local chat** exactly once. Find the new chat on B under Conversations if it did not open immediately. Verify the chosen pilot, local folder and one request. Check the original draft, switches and approvals on B are unchanged. Check the original chat on A has no harness task or result. Normal sync can make the new conversation visible separately.
5. Wait for the pilot to reply and sync to settle, then run the linked check on B. Use `chat` if there was no default project. For a pinned default project use `project` instead. Check the actual folder yourself in the app.

   ```sh
   node scripts/linked-harness-check.mjs linked "PROFILE" "MIRROR_ID" "RUN_ID" "CODE" chat --require-reply
   ```

6. Repeat the owner check on A. Require the same code, all three checks successful, and all the manual observations above. For the other folder mode, use a suitably configured test pair and a fresh source chat. Record any untested mode as pending.

## Interpret the evidence

Exit 0 means the selected local journal checks matched. Exit 1 means the check failed or lacked evidence. Never edit a journal to get a match. The checker reads only the specified chats’ direct, regular metadata and journal files, up to 64 KiB and 1 MiB respectively, with at most 256 events. It requires exactly one human message per chat. It emits fixed messages and the owner trial code. It does not read pairing data, attachments, project contents or settings.

The checker rejects duplicate event IDs in each chat and checks for the draft marker across decoded metadata and journal fields, including titles and attachment names. The linked check matches the imported source identity, requires a distinct local chat and checks the first event for exactly one occurrence of the owner trial code (and no other run marker), a harness flag, one addressed pilot and no attached files or history references. It also checks for the source marker in the run and the run marker in the source.

For `--require-reply`, use an updated worker that saves the local launch fingerprint, as in 0.6.26 and 0.6.28. An ordinary harness in an existing chat can produce the same request and reply. The checker compares the saved fingerprint against the new chat ID, addressed pilot, recorded project folder or **Chat files**, and **Chat** access. It uses the saved metadata without opening the project. A missing or mismatched fingerprint leaves the trial unverified.

The single-reply trial also requires exactly one nonempty message after the request, sent by the addressed pilot with the request ID as its trigger. Status notes do not count as replies. All activity in the new chat must be local, with trigger and history references pointing only to earlier events in that chat. Omitting the flag lets you diagnose the request before a reply arrives. A passing request alone leaves reply verification pending.

A journal cannot establish which button was pressed, prove two physical installations, confirm live approvals or verify the response quality. The code is a correlation aid. Keep the manual checks separate.

Record only versions, OS pair, folder mode, the three check outcomes, and whether the displayed folder, pilot, draft, switches, approvals and chat separation matched. Use **pending** for any observation you could not make.

## Check a queued launch

On an updated worker, open a disposable chat with **Chat files** selected. Start a harmless local run while the pilot is busy. Change the default to a disposable project before dispatch. The request should stop and ask you to check settings. Verify no project context or request went to the pilot. Repeat after restarting the worker and with a changed pilot access setting. Restore the original choices before running the unchanged control.

The local journal stores a fingerprint of the selection. Linked peers receive neither the fingerprint nor the folder path through this field. Older workers can read the journal but cannot enforce this check. The automated tests use isolated records. A linked installation trial is still required.

### Installed synthetic queued controls (2027-01-02)

The [installed Linux 0.6.26 trial](https://github.com/Ag3nt47/consilium-ai/actions/runs/53307769424/job/165087805315) on [#998](https://github.com/Ag3nt47/consilium-ai/pull/998) used two unprivileged disposable profiles in a loopback-only namespace on one Ubuntu host. Changing Chat files to a default project and changing pilot access from Read to Chat while the request was queued each produced one refusal tied to that submitted request and zero pilot turns. Both refusals preserved the original source journals, unsent draft and switches. Unchanged Chat files and project controls each produced one request and one scripted reply; the mirror REQUEST denial remained one denial per journal, one pilot turn and an untouched project after exit. The separate general CI and CodeQL passed. This is not a two-physical-computer trial and does not complete the Settings row.
