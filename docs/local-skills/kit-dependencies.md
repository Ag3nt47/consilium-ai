# Packages: install what a project needs, add one, fix "module not found"

Install a project's packages, add or update one, and fix missing-module errors, for each language.
Keywords: install, dependency, dependencies, package, packages, module not found, cannot find module, import error, npm install, pip, cargo add, requirements, lockfile, node_modules, venv, version

## First: what is this project and what is installed

```{shell}
{tool:project-check}
```

A "command not found" for the package manager itself: run the `tool-check` tool (`kit-toolbox`).
Installing a program on the computer is the human's decision: ask with one `REQUEST:` line.

## Install what the project already lists

Do this when the project is new to this computer, or after pulling changes to its package file.

| Project file | Command | It needs |
|---|---|---|
| `package-lock.json` | `npm ci` | the internet |
| `package.json` only | `npm install` | the internet |
| `pnpm-lock.yaml` | `pnpm install --frozen-lockfile` | the internet |
| `requirements.txt` | `python3 -m pip install -r requirements.txt` (inside the virtual environment) | the internet |
| `pyproject.toml` | `python3 -m pip install -e .` (inside the virtual environment) | the internet |
| `Cargo.toml` | `cargo fetch` (a build does it too) | the internet, first time |
| `go.mod` | `go mod download` | the internet, first time |

## Python: always inside the project's virtual environment

```bash
python3 -m venv .venv
. .venv/bin/activate
python -m pip install -r requirements.txt
```

```powershell
py -m venv .venv
.\.venv\Scripts\Activate.ps1
python -m pip install -r requirements.txt
```

Each command box starts fresh: activate again in the same box before `python` or `pytest`. Never
`sudo pip`, and never `pip install` outside a virtual environment.

## Add one package

| Language | Command | It changes |
|---|---|---|
| JavaScript | `npm install NAME` (only for tests or build: `npm install -D NAME`) | `package.json`, `package-lock.json` |
| Python | `python -m pip install NAME`, then add `NAME` to `requirements.txt` | `requirements.txt` |
| Rust | `cargo add NAME` | `Cargo.toml`, `Cargo.lock` |
| Go | `go get example.com/pkg@latest` | `go.mod`, `go.sum` |

Add a package only when the task needs it and the standard library cannot do the job. Say in one
line which one and why. Commit the package file and its lock file together.

## "Module not found", "cannot find module", "unresolved import"

1. Is the name spelled as in the package file? Search it: `grep -n "NAME" package.json` (or
   `Cargo.toml`, `requirements.txt`).
2. Listed but not installed: run the install command from the table above.
3. Not listed: it is a file of this project (check the path and the spelling, see `kit-find-code`)
   or a package to add.
4. Python only: the virtual environment is not active in this command box.

## No internet

`ENOTFOUND`, `Could not resolve host`, `network is unreachable`, a timeout: the computer is
offline or the download is blocked. Do not retry in a loop. Use what is installed, or write
`BEYOND: #n - needs the internet to install NAME` and take the next task.

## Don't

- Don't delete a lock file to make an error go away.
- Don't update every package (`npm update`, `cargo update`) to fix one thing.
- Don't install globally (`npm install -g`, `sudo`): ask the human.
- Don't commit `node_modules`, `.venv` or `target`.
