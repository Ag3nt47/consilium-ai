# Privacy, licences and documentation

Personal data, licence compatibility, decision records, runbooks for incidents and keeping the rules themselves in order.
Keywords: privacy, personal data, pii, gdpr, ccpa, retention, license, licence, gpl, agpl, copyleft, adr, decision record, documentation, docs, readme, runbook, incident, compliance, legal

## Checklist

- Collect and store only the personal data the feature needs. Say what, why and for how long.
- A user's data can be exported and deleted: every new table with personal data joins that path.
- Test data and fixtures are invented. Never copy production records into a test.
- Before adding a dependency, read its licence. Flag GPL, AGPL or LGPL for a project that is proprietary, MIT or Apache-2.0.
- Record a decision that is hard to reverse as an ADR: Context, Decision, Consequences, Alternatives considered.
- A runbook for an incident says: how to recognise it, the first command to run, how to roll back, who to tell.
- Documentation changes in the same commit as the behaviour it describes.
- A rule is one checkable statement. Review every rule file each quarter and delete what no longer applies.

## Rules

### Privacy and data

- **Do:** list each personal field with its purpose. If you cannot name the purpose, do not collect it.
- **Do:** give each kind of data a retention period and a job that deletes it when the period ends.
- **Do:** make deletion real: the row, its copies in caches and search indexes, and its files.
- **Do:** generate fixtures (`user-1@example.com`, invented names). Anonymise before any data leaves production.
- **Don't:** put personal data in logs, URLs, analytics events, error reports or prompts sent to a service.
- **Why:** GDPR and CCPA give people the right to see and erase their data; you cannot erase what you cannot find.

### Licences

| The project is | Safe to add | Ask the human first |
|---|---|---|
| Proprietary | MIT, BSD, Apache-2.0, ISC | LGPL (linking rules), MPL (file-level), GPL, AGPL |
| MIT or Apache-2.0 | MIT, BSD, Apache-2.0, ISC | LGPL, MPL, GPL, AGPL |
| GPL | GPL-compatible licences | AGPL, anything "non-commercial" |

- **Do:** check with the project's tool (`cargo deny`, `license-checker`, `pip-licenses`) and name the licence when you propose a package.
- **Do:** keep the notices file (`THIRD_PARTY_NOTICES`) up to date.
- **Don't:** copy code from a web page or another repository without its licence allowing it; say where it came from.
- **Why:** a copyleft dependency can oblige the whole program to be published under the same licence.

### Architecture decision records

```
# ADR 12: Store sessions in the database

Date: 2026-03-04   Status: accepted

## Context
What forces the decision: the constraint, the numbers, what broke.

## Decision
What we will do, in one or two sentences.

## Consequences
What becomes easier, what becomes harder, what must now be maintained.

## Alternatives considered
Each option not taken and the reason.
```

- **Do:** one decision per record; never edit an accepted record, write a new one that supersedes it.
- **Don't:** record what the code already shows; record why.

### Runbooks for incidents

- **Do:** one page per failure: the alert or symptom, how to confirm it, the first safe action, the rollback, the escalation contact.
- **Do:** write commands that can be copied and say what output to expect.
- **Don't:** rely on memory at three in the morning.

### Keeping rules in order

- **Do:** version rule files with the code; change them by pull request.
- **Do:** each quarter remove rules that work around a model, a tool or a bug that is gone.
- **Don't:** write filler: "use proper error handling", "follow best practices", "write clean code".
- **Test:** could a reviewer point at a line and say "this breaks rule N"? If not, rewrite the rule or delete it.
