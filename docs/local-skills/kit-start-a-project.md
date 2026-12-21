# Starting a new project or adding a piece to one

The standard generator command for each kind of project, and the files every project needs.
Keywords: new project, scaffold, create app, start a project, set up, setup, init, template, boilerplate, generator, gitignore, readme

Run a generator inside the project folder Consilium gave you. Most need the internet once to
fetch packages; if a command reports a network error write `BEYOND: #n - needs the internet`.

## Generators

| You want | Command |
|---|---|
| Rust program | `cargo new name` (library: `cargo new --lib name`) |
| Node package | `npm init -y` |
| React + TypeScript web app | `npm create vite@latest name -- --template react-ts` |
| Plain TypeScript | `npm init -y && npm install --save-dev typescript && npx tsc --init` |
| Python project | `python3 -m venv .venv` then `mkdir src tests` and a `pyproject.toml` |
| Go module | `go mod init example.com/name` |
| .NET console app | `dotnet new console -o name` |
| Tauri desktop app | `npm create tauri-app@latest` |
| Git repository | `git init` |

A generator that asks questions will hang in a command box. Pass every answer as a flag, as in
the table (`-y`, `--template`), or ask the human to run it.

## Files every project needs

`.gitignore` (keeps build output and secrets out of Git):

```bash
cat > .gitignore <<'EOF_FILE'
node_modules/
dist/
target/
.venv/
__pycache__/
*.log
.env
.DS_Store
EOF_FILE
```

`README.md` with three things: what it is (one line), how to run it (the exact command), how to
test it (the exact command).

## Add one piece to an existing project

1. Find a file that already does something similar and read it (see `kit-find-code`).
2. Copy its shape: same folder, same naming, same way of exporting and testing.
3. Register the new piece wherever the similar one is registered. Search for the similar one's
   name to find every such place: `grep -rn "similar_name" src`.
4. Add a test beside the similar one's test.

## Adding a package

A new dependency changes the project for everyone. Say which one and why in one line first:
`REQUEST: add the <name> package for <reason>?` Then, once approved:
`cargo add name`, `npm install name`, `python3 -m pip install name`, `go get module/path`.
