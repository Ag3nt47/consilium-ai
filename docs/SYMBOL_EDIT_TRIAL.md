# Document 5: bounded command-line edit trial

**Status:** partial (Deterministic symbol maps and bounded edits, 🟡). This
trial does not promote the row in UPGRADE_STATUS.md.

## Scope and setup

Trial base: `12918e7ede5737c7723e9a9b7b20b9ef8a7b84f2` (0.6.25).
Linux, Node 24.24.0, installed `typescript-ast` 5.9.3 (the checkout's
lockfile version). Used a sparse detached checkout on tmpfs and the
existing dependency installation; no new dependency, provider, credentials,
network access or application build was needed for the trial. The commands
below run the production CLI and real TypeScript parser against disposable
files and a separate real Git repository with a linked task worktree.

## Reproduction and result

The old editor verified that the edited file parsed and the selected name
occurred once, but did not verify that the resulting declaration occupied
the entire replacement range. A second statement, binding, member or
comment could change the structure outside the chosen declaration. The
candidate requires the resulting JS/TS symbol to cover the exact inserted
range and retain its outline kind before saving. Text-based outlines are
unchanged; they do not provide the same AST boundary.

A direct trial started with this tracked `sample.ts`:

```ts
function task() { return 1; }
function keep() { return 7; }
```

Read `task` with `node scripts/symbol-edit.mjs sample.ts task`. Its mark
was `2c3b384a1302`. In the linked worktree, offered this replacement via
`--mark 2c3b384a1302 --with -`:

```ts
function task() { return 2; }
run();
```

| Check | Main | Candidate |
|---|---|---|
| Out-of-bound statement | Exit 0; extra statement written | Exit 1; exact-declaration refusal |
| Original SHA-256 | `f347423f950cca4fa46648c64d6cf219eee5c9163259c15028d188e01db05ba7` | Same |
| After attempted edit SHA-256 | `70b79ed2bf0a4b1fa2576f92ea1058a9f1021f587f1bb6418c99c1d75cd91558` | Original, no diff |

The candidate then accepted only `function task() { return 2; }` with
exit 0 and SHA-256
`51be15ce44351748a37ed590e2a8f7d7cd77e613a4e2d95e01884887976f2e8f`.
Git showed a one-line replacement; the original checkout remained clean
and byte-identical. Repeated `symbol-map.mjs` calls returned identical
output: two rows, `1 function task` and `2 function keep`. The fixture
source was never executed.

## Regression checks

On unmodified main with the new `tests/symbol-edit.test.mjs`:
`node --test tests/symbol-edit.test.mjs` exited 1 (1 passed, 5 failed,
0 skipped). All five refusals instead returned exit 0.

On the candidate:

```sh
node --test tests/symbol-edit.test.mjs scripts/symbol-map.test.mjs tests/text-outline.test.mjs
```

39 passed, 0 failed, 0 skipped, exit 0. The regressions cover extra statements,
extra bindings, extra members, a comment hiding the following declaration,
a changed outline kind, deterministic qualified spans, CRLF/BOM/Unicode
preservation, a valid edit, invalid syntax and a stale mark. Refusal tests
check original bytes and that no draft is left behind. Existing text-outline
and application preview tests also pass.

## Remaining acceptance

The CLI trial is real filesystem and parser evidence, not installed desktop
or AI-provider acceptance. It does not establish strict AST node-kind or
nested-declaration parity with the app preview, project type/behavior
checking, bounds for every text language, or concurrent-edit locking.
The updated native webview, separate edited download and installed-model
approval workflow on Linux, Windows and macOS remain open, as listed in
Document 5. No version or ledger changes.
