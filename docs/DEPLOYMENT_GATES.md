# Deployment gates

```
node scripts/deployment-gates.mjs              every gate and what it rests on
node scripts/deployment-gates.mjs --run        also runs the named Node tests
node scripts/deployment-gates.mjs --stage 4    ends with an error while stage 4 is closed
```

The gates are in [deployment-gates.json](deployment-gates.json). A gate rests on named tests, or on a figure in a saved measurement, or it says what is missing. A test pins that every named test exists and is not switched off.

**Stage 2 (safety)** is open. **Stage 3 (skills)** waits for a run of the skills in an installed app on all three systems. **Stage 4 (several computers as one mesh)** is closed. Its security gates are met. Its hardware gates are not:

- On the two computers that were measured, a split model was slower than one computer alone: 5.24 against 5.74 tokens a second with one layer on the second, and slower with more ([measurement](LLAMA_SPLIT_BENCHMARK_2026-12-05.md)).
- Pulling the cable has not been tried on two computers ([steps](PEERLINK_PHYSICAL_TRIAL.md)).
- Every recorded trial used two computers.

So a whole model on the computer that fits it best stays the way to use several computers. To open a gate, record the trial and put its figure or its test into the file.
