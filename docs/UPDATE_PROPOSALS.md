# Update proposals

Settings → Tools turns it on; Control Room → **Proposed updates** opens it. In the browser demo: `?proposals=1`.

One proposal is one small change with its evidence.

1. The subject comes from the project: a check that fails on GitHub, an open entry of its own list, or your own words.
2. After your yes, an AI gets the evidence (which checks fail in a fresh copy and how, and the last commits to the files concerned), chooses at most six files and writes the edits. They are tried in the copy. What a check says goes back to it, at most twice.
3. Another AI reads the patch. What it finds goes back the same way.
4. What passes is one commit on `consilium/update-…`. You read it, and a card asks whether to merge it.
5. From then on the panel shows how far it is: merged, on GitHub, checked there, in a release, in the build that runs here.

A change cannot touch the lists of checks and hooks or the scripts of a `package.json`. It can change a test, and a weakened one would pass: that is what the reviewer and your own reading are for.

Pushing and releasing stay yours. With only one AI ready there is no second reader, and the panel says so.

Code: `src-tauri/src/update_proposal.rs`, `src/features/update-proposals/`. Tests: `update_proposal_tests.rs`.
