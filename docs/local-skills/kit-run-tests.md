# Running tests and reading the first failure

Which command builds and tests each kind of project, how to run one test, and what to read.
Keywords: test, tests, run, check, verify, build, compile, lint, failing, failure, passes, cargo, npm, pytest, go test, typecheck

## Which kind of project is it

The `project-check` tool prints this for the folder you are in (`kit-toolbox`). By hand, look for
one of these files in the project folder (`ls` or `Get-ChildItem`, once):

| File | Build / check | All tests | One test |
|---|---|---|---|
| `Cargo.toml` | `cargo check` | `cargo test` | `cargo test name_of_test` |
| `package.json` | `npm run build` | `npm test` | see the `scripts` in `package.json` |
| `pyproject.toml`, `pytest.ini`, `tests/` | `python3 -m compileall -q .` | `python3 -m pytest -q` | `python3 -m pytest -q tests/test_x.py::test_name` |
| `go.mod` | `go build ./...` | `go test ./...` | `go test ./pkg -run TestName` |
| `pom.xml` | `mvn -q compile` | `mvn -q test` | `mvn -q test -Dtest=ClassName` |
| `build.gradle` | `./gradlew build -x test` | `./gradlew test` | `./gradlew test --tests ClassName` |
| `*.sln`, `*.csproj` | `dotnet build` | `dotnet test` | `dotnet test --filter Name` |
| `Makefile` | `make` | `make test` | read the `Makefile` targets |

For `package.json`, see what exists before guessing:

```bash
node -e "console.log(require('./package.json').scripts)"
```

Common ones: `npm run build`, `npm test`, `npm run lint`, `npx tsc --noEmit` (type check only),
`node --test tests/one.test.mjs` (one file with Node's own test runner).

## Run the narrowest check first

Run the one test for what you changed, not the whole suite. Keep the output short:

```bash
cargo test page_count 2>&1 | tail -30
```

```powershell
cargo test page_count 2>&1 | Select-Object -Last 30
```

## Read the result

- Find the summary line first: `test result: ok`, `passed`, `failed`, `error`.
- On failure read the FIRST error, not the last. Later errors are often caused by the first.
- An error names a file and line (`src/pager.rs:44:9`). Read 10 lines around it, fix, run again.
- `warning` lines are not failures. Leave warnings that were there before your change.

## Before saying a task is done

1. The narrow test passes.
2. The build or type check passes (`cargo check`, `npm run build`, `npx tsc --noEmit`).
3. Say which commands you ran and their summary line. If there is no test, say so.

## If the test tool is missing

`command not found` or `is not recognized` means it is not installed. Don't install anything by
yourself. Write `BEYOND: #n - needs <tool> installed` and take the next task.
