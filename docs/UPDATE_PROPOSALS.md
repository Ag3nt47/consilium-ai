# Update proposals

Settings → Tools turns it on; Control Room → **Proposed updates** opens it. In the browser demo: `?proposals=1`.

## Review failed checks before work starts

Turn on **Settings → Tools → Propose one update from the evidence**. The GitHub watcher now prepares a local repair plan when an active project's checks fail. It replaces the automatic request for the council to fix and push. Switching this feature off restores that request. Agents that explicitly asked to wait for a check still receive its result.

Choose the failing repository as the conversation's project, then open **Control Room → Proposed updates → Review watchdog draft**. A draft combines guidance for the failed jobs and operating systems. It uses up to 24 job labels, reading at most 256 characters of each. Only recognized categories, fixed guidance and a commit ID appear in the plan. Drafting reads no logs, contacts no AI, runs no project checks and changes no files.

There is one current draft per watched repository. A new result replaces it. **Ask to start** opens an approval card. The app checks the latest local status again at approval. A result older than two minutes, a changed plan or a local checkout at a different revision blocks the request. Let the watcher refresh and review the new draft. A plan suggests where to look. It does not diagnose the cause or create a patch before approval.

## From proposal to branch

One proposal is one small change with its evidence.

1. The subject comes from the project: a check that fails on GitHub, an open entry of its own list, or your own words.
2. After your yes, an AI gets the evidence (which checks fail in a fresh copy and how, and the last commits to the files concerned), chooses at most six files and writes the edits. They are tried in the copy. What a check says goes back to it, at most twice.
3. Another AI reads the patch. What it finds goes back the same way.
4. What passes is one commit on `consilium/update-…`. You read it, and a card asks whether to merge it.
5. From then on the panel shows how far it is: merged, on GitHub, checked there, in a release, in the build that runs here.

A change cannot touch the lists of checks and hooks or the scripts of a `package.json`. It can change a test, and a weakened one would pass: that is what the reviewer and your own reading are for.

Pushing and releasing stay yours. With only one AI ready there is no second reader, and the panel says so.

Code: `src-tauri/src/ci_draft.rs`, `src-tauri/src/update_proposal.rs`, `src/features/update-proposals/`. Tests: `update_proposal_tests.rs`.
