# Deployment gates

```
node scripts/deployment-gates.mjs              every gate and what it rests on
node scripts/deployment-gates.mjs --run        also runs the named Node tests
node scripts/deployment-gates.mjs --stage 4    ends with an error while stage 4 is closed
```

[deployment-gates.json](deployment-gates.json) lists the evidence for each stage. A disabled or empty stage stays closed, as do stages that depend on it.

The default command checks test declarations and reads saved measurements. Add `--run` to run each named Node test. The exact test in the listed file and every reported child case must pass. Skips, TODOs and a filter that matches nothing fail the check. A test failure gives `--run` a nonzero exit code. Use `--stage 4` to require the entire stage to be open, including its prerequisites.

Rust entries show declarations only. CI runs the Rust tests. This command does not run installed apps, benchmark computers or simulate a cable outage.

**Stage 2 (safety)** is open. **Stage 3 (skills)** waits for a run of the skills in an installed app on all three systems. **Stage 4 (several computers as one mesh)** is closed. Its hardware gates still need evidence.

- On the two computers that were measured, a split model was slower than one computer alone: 5.24 against 5.74 tokens a second with one layer on the second, and slower with more ([measurement](LLAMA_SPLIT_BENCHMARK_2026-12-05.md)).
- Pulling the cable has not been tried on two computers ([steps](PEERLINK_PHYSICAL_TRIAL.md)).
- Every recorded trial used two computers.

So a whole model on the computer that fits it best stays the way to use several computers. To open a gate, record the trial and put its figure or its test into the file.
