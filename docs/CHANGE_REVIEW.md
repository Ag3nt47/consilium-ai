# Change review

Consilium can read every new change in your projects against rules, and let two AIs argue about it.
Both parts are off until you turn them on (Settings, Council, or Control Room, Guard, Change review).

## Rules for every change

With **Review every new change** on, Consilium looks twice a minute at the Git projects of the
conversations you used in the last three days (at most eight). It reviews each new commit, and the
work that is not committed once it has stopped changing. Copies its own jobs work in are left out.
When more than ten commits arrive at once, the newest ten are reviewed and the review of the oldest of
them says how many were not. The commits a merge brings are reviewed, the merge itself is not.

- It only reads. No command of the project runs, no Git hook runs, no model is asked, nothing leaves
  the computer. What was there before the first look is not reported.
- A warning or worse is said once in the project's newest conversation, not again when the same work
  is committed. Commits made while Consilium was closed are in the list, but not said in the chat.
- It blocks nothing. The one exception is [Test-first repair](REPAIR_LOOP.md), which does not hand
  over a repair with a serious finding.
- **Review open work** and **Review whole project** work with the switch off too.

A review that could not read everything says "Not whole" and why.

## Policy as data

A rule is an entry in a JSON file: which files, one question about the change, how serious, and the
requirement it stands for (`control`), such as a CWE number or a line of your own handbook.

```json
{ "version": 1, "name": "Our rules", "rules": [
  { "id": "no-print", "title": "Use the log, not print", "severity": "warning",
    "control": "Handbook 4.2", "why": "The log has the time.",
    "paths": ["src/**"], "except": ["src/tools/**"],
    "check": { "kind": "added", "pattern": "\\bprint\\(" } } ] }
```

| `check.kind` | Finds |
|---|---|
| `added` | a new line that matches `pattern` and not `unless`; with `without`, only when no file of those names changed too |
| `added_context` | a new line matching `pattern` followed by a different new line matching `then` within the next `within` lines |
| `removed` | a line that was taken out and matches `pattern` |
| `secret` | a new line with something Consilium would mask as a secret |
| `touched` | any change to the file |
| `size` | at least `lines` new lines while no file in `without` changed |

`paths` knows `**/` (any folders), `**`, `*` and `?`. Severities are `note`, `warning`, `serious`.

There are three sources: Consilium's 17 rules (`src-tauri/src/project_rules/built_in.json`), your own
(tab **Your rules**), and the project's `.consilium/rules.json`. You can switch single rules off. A
project's file can only add rules, because the AIs can write there, and a change to it is a finding.
A file that cannot be used is named in every review instead of being passed over.

### Checking nearby lines

Add an `added_context` rule in **Your rules** or the project's rules file to check a pair of lines.
For example, this rule flags a call to `publish` in the next three lines after `beginBatch` if
the code skips `validateBatch`.

```json
{ "version": 1, "rules": [
  { "id": "check-batch", "title": "Validate a batch before publishing", "severity": "warning",
    "paths": ["src/**"], "except": ["src/generated/**"],
    "check": { "kind": "added_context", "pattern": "\\bbeginBatch\\(",
      "then": "\\bpublish\\(", "within": 3, "unless": "\\bvalidateBatch\\(" } } ] }
```

- Set `within` to 1 through 8. Use 1 for adjacent lines. Both patterns are regular expressions
  checked separately on individual lines. Neither may match empty text.
- Only consecutive additions in one file count. An unchanged line, a line over 2,000 bytes or
  a match for `unless` anywhere in the pair (including either end) cancels the pending match.
- A new opening match restarts the count. The first closing match ends it. The finding points
  to that closing line in the new file and includes only its masked excerpt. Each rule reports
  at most 20 findings per review.
- Use `without` as for `added` to skip changes that include companion files. Whole-project
  review treats every line as new and skips rules with `without`.

These checks look for text patterns. They can match comments and cannot follow data through a
program. A clean review can still miss a fault.

## Red and blue readers

With **Red and blue readers** on, two different AIs read each new commit, at most 12 a day. The red
reader lists what could go wrong; the blue reader confirms or refutes each point with a reason. An AI
never judges its own points. **Ask two AIs** does the same for one change, also
with the switch off, because you ask for it. At most three changes are read at a time; when more commits
come at once, the others are left for a click.

The text of the change goes to the providers of both AIs, with secrets masked, and uses their plans.
Files that usually hold secrets (`.env`, `*.pem` and the like) are left out of it whole.
They get no project folder in that conversation, and what they write is only read as a list. A change
of more than 60,000 characters is cut, and the panel says so.

Code: `change_review.rs`, `project_rules.rs`, `review_readers.rs`, `one_answer.rs`,
`src/features/change-review`.
