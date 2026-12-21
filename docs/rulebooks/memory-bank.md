# Memory bank

Four small files in a project that carry what the next session needs: the brief, the stack, the current work and the decisions.
Keywords: memory, memory bank, notes, context, projectbrief, techcontext, activecontext, decisionlog, decision log, remember, session, handoff, hand off, resume, continue where

## Checklist

- At the start of work in a project, read `memory/activeContext.md` if it exists, then only the other memory files the task needs.
- `projectbrief.md`: goals, hard constraints, what the project will not do. Changes rarely.
- `techContext.md`: exact versions, the commands to build, test and run, environment variables (names only), quirks.
- `activeContext.md`: the task in hand, what changed last, the next three steps. Rewrite it; do not append for ever.
- `decisionLog.md`: one short entry per decision: date, decision, why, what was rejected.
- Update `activeContext.md` when you stop, and `decisionLog.md` when you choose between approaches.
- No secret and no personal data in any memory file. Keep each under 200 lines.
- In Consilium, `MEMORY: now <text>` and `MEMORY: decision <text>` on lines of their own are saved to `activeContext.md` and `decisionLog.md`; `REMEMBER:` saves a fact for every conversation.

## Rules

### The four files

```
memory/
  projectbrief.md    why the project exists; constraints; non-goals
  techContext.md     stack and versions; dev commands; environment; tooling quirks
  activeContext.md   current task; recent changes; next steps; open questions
  decisionLog.md     dated decisions with reasons and rejected alternatives
```

- **Do:** keep them in the repository so every AI and every person reads the same thing.
- **Do:** write facts, not narration: "Tests: `npm test -- --run`. Needs Node 22."
- **Don't:** duplicate the README or the code. Link to them.

### activeContext.md

```
# Active context

Updated: 2026-03-04

## Now
Paging: the last page is skipped when the total divides evenly.

## Done recently
- Reproduced with a test in tests/pager.test.ts (fails).

## Next
1. Fix the off-by-one in src/pager.ts lastPage().
2. Run the pager tests.
3. Check the list view by hand.

## Open questions
- None.
```

- **Do:** replace the sections each time. Old entries belong in Git history.
- **Why:** a small model reads the first lines most carefully; they must be current.

### decisionLog.md

```
## 2026-03-04 Cursor pagination, not page numbers
Why: rows are inserted while users page; offsets skip or repeat rows.
Rejected: offset and limit (simple, wrong under inserts).
```

- **Do:** record a failed experiment too, with what failed, so it is not tried again.
- **Don't:** record a choice that is obvious from the code.

### When to write

| Moment | Write |
|---|---|
| You chose between two approaches | `decisionLog.md` |
| A command or a version was hard to find | `techContext.md` |
| You stop with work unfinished | `activeContext.md` |
| The goal or a constraint changed | `projectbrief.md`, and tell the human |

### In Consilium

- The council's shared memory holds short facts for every conversation: write `REMEMBER: <fact>` on a line of its own.
- A project's own notes file is read into each AI's instructions; local AIs get a shortened copy.
- When a project has memory files, an extract of them is put into each AI's instructions, sized to the model: what is current first, then the brief, the technical notes and the latest decisions.
- `MEMORY: now <text>` appends to `memory/activeContext.md`, which keeps its newest twenty entries. `MEMORY: decision <text>` appends to `memory/decisionLog.md`. Each entry gets the date and who wrote it, and a key or token in it is masked.
- `projectbrief.md` and `techContext.md` are ordinary files: read them with a command box, change them with `edit-file`.
- The human can switch this off in Settings ("Keep a project memory").
