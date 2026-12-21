# Data, databases, APIs and operations

Migrations, API contracts, logging and tracing, caching, concurrency, testing and local setup.
Keywords: database, sql, migration, schema, api, rest, endpoint, http, pagination, logging, log, telemetry, tracing, cache, concurrency, race, transaction, coverage, mock, docker, compose, env, devops

## Checklist

- A migration is backward compatible and has a written rollback: add first, switch, remove later.
- Every foreign key and every column used in a filter or a join has an index.
- Resources are plural nouns; status codes mean what HTTP says; every list is paginated with a limit.
- A request that changes something accepts an idempotency key, so a retry does not do it twice.
- Logs are structured (JSON) with a trace id. Never log a password, a token or personal data.
- Every cache entry has an expiry and a named way to be invalidated.
- Shared state is changed inside a transaction or under a lock; async work can be cancelled.
- Unit tests cover at least 80% of lines; external services are replaced at the boundary; no test depends on time, order or the network.
- One command sets the project up: pinned tool versions, `.env.example`, Docker Compose for services.
- Keep the OpenAPI description in step with the code.

## Rules

### Database migrations

Expand and contract, in separate releases:

1. **Expand:** add the new column or table, nullable or with a default. Old code still works.
2. **Migrate:** write to both, copy old data in batches, switch reads.
3. **Contract:** remove the old column only when no running code uses it.

- **Do:** write the `down` step and run it once before merging.
- **Do:** add indexes without locking the table where the database allows (`CREATE INDEX CONCURRENTLY`).
- **Don't:** rename or drop a column in the same release that stops using it; edit a migration that has already run anywhere.
- **Why:** during a deploy, old and new code run at once.

### API contracts

| Situation | Status |
|---|---|
| Read worked | 200 |
| Created | 201 with the new resource's location |
| Accepted, will finish later | 202 |
| Nothing to return | 204 |
| The request is wrong | 400 (422 for a field that fails validation) |
| Not signed in / not allowed | 401 / 403 |
| No such resource | 404 |
| Conflict with current state | 409 |
| Too many requests | 429 with `Retry-After` |

- **Do:** `GET /orders/42/items`, not `/getOrderItems`. One error shape everywhere: `{ "error": { "code", "message", "field" } }`.
- **Do:** cursor pagination with a default and a maximum `limit`; never return an unbounded list.
- **Do:** `Idempotency-Key` on `POST` that creates or pays.
- **Don't:** break a published field; add a new one or a new version.

### Observability

- **Do:** one JSON object per log line: `time`, `level`, `event`, `trace_id`, and fields. Pass the trace id on every outgoing call.
- **Do:** an OpenTelemetry span around each request and each call to another service.
- **Don't:** log request bodies, authorization headers, tokens, e-mail addresses or names. Redact at the logger.
- **Why:** logs are read by more people and kept longer than the database.

### Caching and concurrency

- **Do:** state for each cache what it holds, its TTL, and the event that invalidates it.
- **Do:** read-modify-write inside one transaction or with a version check (optimistic lock).
- **Do:** pass a cancellation signal through async work and release resources when it fires.
- **Don't:** check then act in two steps on shared state; hold a lock across a network call.
- **Do:** choose the transaction isolation level on purpose and say which in a comment where it matters.

### Testing

| Layer | Share | What it covers |
|---|---|---|
| Unit | Most | One function or class, no I/O, milliseconds |
| Integration | Some | A module with its real database or file system |
| End to end | Few | The paths a user cannot do without |

- **Do:** mock at the edge you own (your HTTP client wrapper), not inside a library.
- **Do:** fix the clock and the random seed; create the data each test needs.
- **Don't:** `sleep` to wait for something; share state between tests; call the real network.

### Local setup

- **Do:** `docker compose up` for databases and queues; a `.env.example` listing every variable with a safe default; tool versions pinned (`.tool-versions`, `rust-toolchain.toml`, `.nvmrc`).
- **Do:** one bootstrap command (`make setup` or `./scripts/bootstrap`) that a new machine can run.
- **Don't:** rely on something installed by hand that is written down nowhere.
