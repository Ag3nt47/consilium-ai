# Trial and measurement

Settings → Tools turns it on; Control Room → **Trial and measurement** opens it. In the browser demo: `?evolve=1`.

You name up to four files, what you want, and a command that measures it. The AIs propose small changes. Consilium tries each one in a copy of the project, combines the best with Git's own merge, and goes on for as many rounds as you allow.

- **Before it starts**, a card in the chat names the files, the AIs that read them, the commit, and every command that will run. Your yes counts once, for exactly that.
- **In the copy**, the project's checks run first. A change that fails one is out, however well it measures. If the project fails its own checks as it is, nothing is tried.
- **A measurement** is made three times and the middle value counts. The winner is measured again five times, turn about with the start, before it is believed.
- **The winner** comes back as one commit on `consilium/evolve-…`. A second card, with the exact commits, asks whether to merge it. If the project has moved on, the merge is refused.

The AIs only write text: they have no tools here. What they wrote does run, with your rights, when the checks and the measurement run it. The copy keeps your project apart. It is not a sandbox.

A change can touch neither `.git`, `.github`, `.githooks`, `.husky` and `.consilium` nor the scripts of a `package.json`. Tests and build files are source like any other: if you name one, or your measuring script, an AI can change what it proves. Read the patch before you merge.

The form flags likely test and benchmark files, build manifests and paths named directly
in a command. It cannot resolve indirect imports or shell expansions. Keep the scoring script
outside the editable list. Before each repeat, Consilium restores tracked files and clears
ordinary untracked files in the trial copy. Ignored caches and external state can still
affect later samples. The last explicit score must be finite. A malformed final score
discards the result even if the program printed an earlier warm-up score.

A run stops when you press Stop, turn the switch off or close Consilium, or when the freeze controls end the answer it waits for. An AI over its spending limit is not asked. What it had measured stays in the list.

Code: `src-tauri/src/evolve.rs`, `src-tauri/src/candidate.rs`, `src/features/evolve/`. Tests: `evolve_tests.rs`, `candidate_tests.rs`, `tests/evolve.test.mjs`.

## Installed Linux real-model trial

On 2027-01-02 the [native installed trial](https://github.com/Ag3nt47/consilium-ai/actions/runs/53316390508/job/165114829464) on [#1013](https://github.com/Ag3nt47/consilium-ai/pull/1013) at `8c6c84fb2da190ea1ad80f9713b06c3d640f3d15` verified the public 0.6.27 tag, installed DEB and executable. The workflow compared five engine and two panel source files against that published tag; all seven also match 0.6.28 main and the current staged evidence stack. The runner used a disposable unprivileged Linux desktop, a private loopback-only provider and a synthetic Git project. Qwen2.5-Coder-0.5B-Instruct Q4_K_M ran on CPU in a fresh context for each request. A response grammar allowed only a bounded constant change, including regressions and duplicates; the model selected the value and returned its text unchanged to Consilium.

* Denied run: no model calls, checks, measurements or branch.
* Approved run: nine real model responses (4,576 tokens) over three rounds, four distinct versions measured three times each, and five alternating pairs of final measurements (22 total). Unchanged correctness checks protected all 840 input records and their order. The starting width 2 produced 420 packets; width 8 produced 105 packets, both with zero spread. This is a 75% reduction in the fixture's packet count, not a measured runtime speedup.
* Native review showed the exact unmerged diff. Separate approval merged the reviewed branch with the expected two parents. Normal exit left a clean checkout, unchanged checks, no remote/tag/release and unchanged installed executable. Negative controls refused altered trial and merge evidence.

This satisfies the outstanding real-model run for Phase 18; it does not establish broader model quality, unrestricted edits or a secure execution sandbox. The independent harness still needs its exact general CI and CodeQL before integration.
