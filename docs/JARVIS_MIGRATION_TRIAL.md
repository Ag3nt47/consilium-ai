# JARVIS profile migration and recovery on Linux

For Document 7, Council task #882, Codex ran the [JARVIS Local 0.4.0 backend](https://github.com/Ag3nt47/JARVIS-Local/tree/8ea657a4e88e4572d55cd534980a688a30856c2e)
from the revision in [Aurelia’s migration audit](https://github.com/Ag3nt47/Aurelia-HUD---Augmentation-Engine/blob/9556f780ec3e5d64fbbd6852551debe379029e74/docs/jarvis-migration-audit.md).
The [Aurelia 0.7.2 migration tools](https://github.com/Ag3nt47/Aurelia-HUD---Augmentation-Engine/tree/9556f780ec3e5d64fbbd6852551debe379029e74/migration/jarvis-v1)
preserved the supported work records and staged preferences. Both rollback paths passed.
JARVIS then restarted and resumed work from the same profile. This was a source run.
Neither an installed JARVIS package nor the Aurelia desktop UI took part.

## Source profile

On Debian 13 x86-64 with Python 3.12.16 and SQLite 3.55.0, each run used a fresh home
and data directory. The only network interface was loopback. All data was synthetic.
JARVIS ran from source with `python -m jarvis --config <fixture.toml> serve`.
Federation and outbound notifications were off. Quiet hours were off for the reminder check.

1. Use JARVIS’s preferences service to enable privacy mode and remove shared roots.
   Start the server and create five tasks and five projects through the HTTP API.
   Exercise every task state and project status, priorities 1–5, offset deadlines,
   multiline and Unicode text, tags and pinned projects.
2. Run the scheduler twice. It recorded one local reminder for the overdue open task
   and none for the cancelled task. The second scan found no further work.
   While the server was running with a nonempty SQLite write-ahead log, Aurelia’s `inspect`
   returned `blocked` with `active_wal`.
3. Stop JARVIS cleanly. Create an inert pending request with its approval service
   and close the database. The source had all 20 application tables. Save the API
   records and hash the closed database and preferences before migration.

## Offline checks

Run the v1 commands in the linked migration guide using separate paths for each
target and backup manifest. Compare the store directly with JARVIS’s responses,
independently of the migration tool’s own verification.

| Check | Observed result |
|---|---|
| Review gates | A separate preferences copy with two roots, a peer URL and a dummy token required review. The report omitted paths, URL and token value. Apply created neither target nor manifest. The missing root stayed absent. |
| Repeatability | Two inspections matched byte for byte, as did two dry runs. Each accepted five tasks and five projects with zero rejections. A changed preferences copy caused `source_hash_mismatch` on apply. |
| Field parity | Three imports passed `verify`. Every persisted task and project field matched the API after mapping the source ID and omitting computed transition choices. The ten UUID mappings and record digests matched across all three stores. |
| Scope | Desktop and integration preferences matched. Settings stayed `staged` and the source identity remained inactive. The store had no approvals or notifications tables and contained no pending request ID. |
| New target | Rollback removed the newly created store. A repeat returned `already_rolled_back`. |
| Existing target | Rollback restored the complete store, including unrelated metadata, byte for byte. The pre-import, backup and restored SHA-256 values all equalled `3643e4e879cb7bd958c06fa4c1771596fecc58278dcd69d21db9fd7685e32e99`. |
| Later changes | In a third store, adding metadata after verification made both verify and rollback return `target_hash_mismatch`. The later edit survived unchanged. |

The JARVIS database and preferences hashes still matched the pre-migration values
immediately before relaunch.

## Fresh JARVIS process

The new server returned all ten work records, the single reminder and the pending
request unchanged. Another scheduler scan delivered no reminder. Posting the same
active task key returned the original task with `created: false`. JARVIS refused an
archived-to-active transition with HTTP 409, accepted the move through planned and
persisted the resulting active status. After shutdown, SQLite’s integrity check passed
and `python -m jarvis --config <fixture.toml> audit-verify` validated all 27 entries,
including both server starts and stops.

## Still open

This trial covers offline staging and JARVIS recovery. Aurelia’s runtime behavior,
quiet hours and broader feature parity still need tests. The next step is to repeat
the migration and rollback on a representative copy of an installed Windows profile
and relaunch the installed application. Keep the original installation available.
