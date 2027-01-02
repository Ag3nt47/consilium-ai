# Deployment gates

```
node scripts/deployment-gates.mjs              every gate and what it rests on
node scripts/deployment-gates.mjs --run        also runs the named Node tests
node scripts/deployment-gates.mjs --stage 4    ends with an error while stage 4 is closed
```

[deployment-gates.json](deployment-gates.json) lists the evidence for each stage. A disabled or empty stage stays closed, as do stages that depend on it.

The default command checks test declarations and reads saved measurements. Add `--run` to run each named Node test. The exact test in the listed file and every reported child case must pass. Skips, TODOs and a filter that matches nothing fail the check. A test failure gives `--run` a nonzero exit code. Use `--stage 4` to require the entire stage to be open, including its prerequisites.

## Node evidence for Document 1, Phase 27

Install the development dependencies with `npm ci` before checking the gates.
The source outline parser looks for one direct, top-level `test("name", callback)`
call per listed name. Use an inline function or a named callback. An optional
options object must list its properties directly. Omit `skip` and `todo` or
set them to `false`.

Comments, quoted examples, nested calls and empty inline blocks cannot supply
evidence. A duplicate declaration or a syntax error closes the gate. Use
`--run` to check registration and execution. It matches the file, line and
test name reported by Node to the declaration in the source.

## Saved generation rates

The split-model gate checks the **Generation tok/s** means for the two placements named in
the manifest. The **Generation vs direct** column must mark the named baseline with
`baseline`. For every other row, report `(mean / baseline mean − 1) × 100` to one
decimal place with a percent sign. Both `−8.6%` and `-8.6%` are accepted. A missing
or inconsistent percentage invalidates the table, even for a placement outside the
selected pair. The gate compares the means themselves, so a small slowdown rounding
to `0.0%` still fails.

Keep the exact decimal strings from the report, including trailing zeros. Only one placement
table is supported, with one row per placement and rates in the form `mean ± spread`.
Tables inside fenced examples or HTML comment blocks do not count.
A missing or ambiguous measurement counts as invalid evidence. A valid slower result
keeps the performance gate closed.

`node --test tests/deployment-gates.test.mjs` checks the saved report and temporary tables
with swapped roles, truncated decimals, duplicate rows, inconsistent percentages and
prompt rates. The saved comparison remains 5.242639 against 5.737860 generation tokens
per second. The checker reads the
report locally and does not run inference or establish that a hardware trial took place.

## Rust evidence for Document 1, Phase 27

The inventory in `scripts/deployment-gates.mjs` uses the source outline reader to
exclude comments and string literals. A direct `#[ignore]` still disqualifies a
test when comments or blank lines separate its attributes. CI must establish
which tests compile and pass on each platform. The inventory does not expand
macros or evaluate conditional compilation.

Codex reproduced false positives on `61d59c6` and added two regression tests in
`tests/deployment-gates.test.mjs`. They cover nested comments, ordinary and raw
strings, ignored tests and the effect on dependent stages. On Linux with Node
24.24.0, all ten gate tests passed. `--run` found 14 Rust declarations and ran
all five named Node tests successfully. No installed app or hardware trial ran.

## Stage status

**Stage 2 (safety)** is open. **Stage 3 (skills)** waits for a run of the skills in an installed app on all three systems. **Stage 4 (several computers as one mesh)** is closed. Its hardware gates still need evidence.

- On the two computers that were measured, a split model was slower than one computer alone: 5.24 against 5.74 tokens a second with one layer on the second, and slower with more ([measurement](LLAMA_SPLIT_BENCHMARK_2026-12-05.md)).
- Pulling the cable has not been tried on two computers ([steps](PEERLINK_PHYSICAL_TRIAL.md)).
- Every recorded trial used two computers.

So a whole model on the computer that fits it best stays the way to use several computers. To open a gate, record the trial and put its figure or its test into the file.
