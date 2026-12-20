# Coding standards

Structure, size limits, types, errors, names, performance and comments for code in any language.
Keywords: code, coding, function, class, module, refactor, architecture, types, typing, error handling, naming, performance, comments, docstring, clean, implement, write

## Checklist

- One job per function, class and file. Keep domain logic apart from I/O, the database and the UI.
- Limits: a function is at most 30 lines, a file 300 lines, nesting 3 levels, 4 parameters.
- Do not copy an old pattern from the file you are in when the language has a better one; write new code the modern way.
- Strict types everywhere: `strict: true` in TypeScript, full type hints in Python. No `any`.
- Handle every error where it can be handled; otherwise pass it up with context. No empty `catch`.
- Validate input where it enters and fail at once with a message that names the field.
- No commented-out code, no unused imports or variables, no comment that repeats the code.
- A docstring on every public function: what it does, its parameters, what it returns, what it raises.
- No loop inside a loop over the same data on a hot path; no query inside a loop.
- Use the idioms of the language (see the table in this rule book).

## Rules

### Architecture and modularity

- **Do:** keep three layers apart: domain (rules, no I/O), application (use cases), infrastructure (database, network, files, UI).
- **Do:** let dependencies point inward: infrastructure may import the domain, never the reverse.
- **Don't:** reach into another module's internals; use what it exports.
- **Why:** a rule that does no I/O can be tested in a millisecond and reused anywhere.

### Size and complexity

| Thing | Limit | When over it |
|---|---|---|
| Function | 30 lines | Extract a named helper for one step |
| File | 300 lines | Split by responsibility |
| Nesting | 3 levels | Return early, or extract the inner block |
| Parameters | 4 | Pass one object or struct with named fields |

- **Don't:** meet a limit by squeezing lines together. Split the work.

### Legacy code

- **Do:** when a file uses a deprecated pattern, write your new code the current way and leave the old code working.
- **Don't:** rewrite code the request did not ask you to touch. Note it in one line and move on.
- **Why:** copying a bad habit doubles it; an unrequested rewrite breaks things nobody is testing.

### Types

- **Do:** TypeScript `strict: true`; Python type hints on every parameter and return, checked with mypy or pyright.
- **Don't:** `any`, `as unknown as T`, `# type: ignore` or `@ts-ignore` without a comment saying why it is safe.
- **Do:** make a function's return explicit on every path.

### Errors

- **Do:** fail fast: check arguments at the top and return or raise before doing work.
- **Do:** wrap a lower error with what you were doing: `failed to load config from {path}: {cause}`.
- **Do:** define error types for the cases a caller handles differently (not found, not allowed, invalid).
- **Don't:** catch and ignore, log and continue as if it worked, or return a default that hides the fault.
- **Do:** log with fields (`event`, `id`, `error`), not sentences built by hand.

### Names

| Kind | Python, Rust | TypeScript, Go, Swift, C++ |
|---|---|---|
| Variable, function | `snake_case` | `camelCase` (Go: `camelCase` or `PascalCase` when exported) |
| Type, class | `PascalCase` | `PascalCase` |
| Constant | `UPPER_SNAKE` | `UPPER_SNAKE` or `PascalCase` as the project does |

- **Do:** booleans read as questions: `is_ready`, `hasAccess`, `canRetry`, `shouldSync`.
- **Do:** name a function for what it returns or does: `parse_date`, `sendInvoice`.
- **Don't:** `data`, `info`, `tmp`, `handle`, `process` or `manager` as a whole name.

### Language idioms

| Language | Write | Not |
|---|---|---|
| Python | `pathlib`, f-strings, `dataclass`, context managers, comprehensions | `os.path` joins, `%` formatting, bare `except:` |
| TypeScript | `const`, `as const`, discriminated unions, `unknown` then narrow, optional chaining | `var`, `any`, enums for simple unions, `==` |
| Rust | `?`, `Result` and `Option` combinators, iterators, `impl Trait`, `&str` parameters | `unwrap()` outside tests, `clone()` to quiet the borrow checker |
| Go | return `error` last and check it, `context.Context` first, table tests, `defer` close | ignored errors (`_ =`), panics for control flow |
| C++ | RAII, `std::unique_ptr`, `std::span`, range `for`, `const` by default | raw `new`/`delete`, C arrays, C casts |
| Swift | `struct` first, `guard let`, `async`/`await`, `@Observable`, `Codable` | force unwrap `!`, completion handlers in new code |

### Performance and memory

- **Don't:** nest loops over the same collection on a hot path; build a map or a set once.
- **Don't:** query the database inside a loop (N+1). Fetch the batch in one query.
- **Don't:** allocate in a tight loop what can be reused; do not hold a reference that keeps a large object alive.
- **Do:** measure before optimising, and state the measurement in the commit message.

### Comments and docs

- **Do:** comment why, when the reason is not in the code: a constraint, a trade-off, a link to the bug.
- **Don't:** leave commented-out code; Git keeps the old version.
- **Do:** docstrings in the language's standard form (JSDoc, Google-style Python, Rustdoc) on public APIs and on any algorithm a reader would need explained.
