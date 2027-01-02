# Installed worker recovery with an incomplete launch record

In Consilium 0.6.24 on Linux, an interrupted edit job with no recorded worker PID
kept a read job in a nested folder queued across two launches. A reader in an
unrelated folder advanced to the provider check. After the app closed and the
synthetic record was moved aside, the nested reader reached that same check.

This [Document 4](WORKERS.md#when-the-launch-record-is-incomplete) trial tests
the installed scheduler. Both readers deliberately named an absent provider.
No AI ran, so the observations cover admission to the queue's next stage only.

## Results from a fresh profile

| Job | First launch | Second launch | Third launch, synthetic record absent |
|---|---|---|---|
| Interrupted editor, project root | Needs you. Step 1 retained its saved result. Step 2 changed from working to cut off. | Same saved job | Still needs you, no automatic retry |
| Reader in the project's child folder | Queued, original job unchanged | Still queued | Needs you, AI absent |
| Reader in a separate project | Needs you, AI absent | Same saved job | Same saved job |

The interrupted step still had one counted attempt and no result. The warning
identified the relative `workers/<job-id>.program` file and pointed to
`docs/WORKERS.md`. It omitted both the private profile path and the launch nonce.
The receipt bytes and SHA-256 digests of all three project files stayed unchanged.
Neither reader recorded an attempt. Both eventually reported “Its AI is not
there any more.” This control distinguished the folder hold from an idle scheduler.

## Reproduction

Use only a disposable fixture. Never modify launch records in a real profile for
this test. Follow [the recovery guide](WORKERS.md#when-the-launch-record-is-incomplete)
for a real interrupted worker.

1. Start a private authenticated Xvfb session and use a fresh home, project,
   XDG directories and `CONSILIUM_DATA`. Disable updates, command execution
   and automatic continuation. Leave the council empty. Create a new conversation
   using the installed CLI, then enable `workers` in the fixture's `features.json`.
2. With the desktop closed, create three UUID-named job files in `workers/`.
   Use the conversation ID, existing absolute folder paths, a unique job ID
   matching each file stem and `agent: "absent-fixture"` for all three. Use
   `stall_minutes: 3`, `after_restart: true`, and timestamps in milliseconds
   with `created_at` and `since` in the recent past. Create a small sample file
   in each folder and record its digest.
3. Set the two readers to `queued` with `read` access and one step with no
   attempts. Set the editor to `running` with `edit` access. Give it a completed
   first step with a saved result and a second step with no result. Set each
   count to one. Give the first try `end: "done"` and `warm: false`, and the
   second `end: "working"` and `warm: true`. Use the job structure in
   [workers.rs](../src-tauri/src/workers.rs).
4. Beside the editor job, create `<job-id>.program` with a new UUID for the
   nonce. The trial used the following fields. No process was launched for
   this synthetic receipt.

   ```json
   {"owner":81234,"nonce":"fe39ef9a-50ae-42d9-9d4d-6a84b4e84096","pid":null,"generation":null}
   ```

5. Launch the desktop twice, keeping the same fixture. In the controlled run
   we checked that the process was alive at three seconds, copied the job
   files, checked digests and stopped the desktop after each observation.
   Compare the saved records with the first two columns above.
6. With the app closed and no actual worker or child processes, move only the
   synthetic receipt into a private backup outside `workers/`. Launch again
   and compare the third column. Check that the editor remains on hold, the
   unrelated job is unchanged and the nested reader has left the queue.

## Scope and limits

The Linux AMD64 Debian package SHA-256 was
`770178878151d2c7d17b15f7ef5dd45b26201c791b433f1436070bd56ea37f75`.
The installed executable matched the binary inside that package, SHA-256
`16a8ea0e2f0d494dd1532b2131de85c11c8dfcd82e88de6ff1ca979c7380b0e1`.
The Git blobs for `workers.rs`, `worker_program.rs` and `background.rs` match
between tag `v0.6.24` and `8c0c26d`.

An initial profile produced the same saved states, but two desktop processes
ended with SIGKILL before we could check the panel controls. The cause is unknown.
The table reports the separate controlled repeat. A real crash during launch,
panel actions, live provider timing, successful task resumption and other
operating systems require separate evidence.
