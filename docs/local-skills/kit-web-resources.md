# Web resources: documentation, generators and calculators

Where to look things up and how to fetch a page as text from a command box when online.
Keywords: docs, documentation, website, link, url, look up, reference, api, internet, online, download, how do i, example, syntax, cheat sheet, package, version, library

You cannot browse. You CAN fetch text with a command box when this computer is online. Keep the
answer short so it fits in your memory:

```bash
curl -sL --max-time 20 "https://cheat.sh/tar?T" | head -40
```

```powershell
(Invoke-WebRequest -UseBasicParsing -TimeoutSec 20 "https://cheat.sh/tar?T").Content -split "`n" | Select-Object -First 40
```

If the fetch fails (offline, blocked, timed out) don't retry it. Write
`BEYOND: #n - needs a web lookup of <what>` and a cloud AI will look it up.

From a source checkout, check that this runbook's public addresses still have
valid HTTPS syntax before asking a local AI to use one:

```bash
node scripts/check-skill-links.mjs --live
```

The checker makes bounded HEAD requests, falls back to a one-byte GET when a
server rejects or does not serve HEAD, skips example addresses containing placeholders, and never
reads or sends credentials from the runbook. It uses static validation by
default; add `--live` only when the computer is online.

Never send anything private in a web address: no file contents, names, paths, keys or tokens.

## Best for a command box (plain text or JSON)

| Need | Address |
|---|---|
| How to use a command, with examples | `https://cheat.sh/COMMAND?T` (for example `tar`, `git-rebase`, `curl`) |
| A short code example in a language | `https://cheat.sh/python/read+json+file?T` (language, then words joined by `+`) |
| Newest version of a Rust crate | `https://crates.io/api/v1/crates/NAME` (field `max_stable_version`) |
| Newest version of an npm package | `https://registry.npmjs.org/NAME/latest` (field `version`) |
| Newest version of a Python package | `https://pypi.org/pypi/NAME/json` (field `info.version`) |
| A file from a public GitHub project | `https://raw.githubusercontent.com/OWNER/REPO/BRANCH/PATH` |
| A project's latest release | `https://api.github.com/repos/OWNER/REPO/releases/latest` |
| A ready `.gitignore` | `https://www.toptal.com/developers/gitignore/api/rust,node,python` |
| A licence text | `https://api.github.com/licenses/mit` (field `body`) |

Read one field from JSON:

```bash
curl -sL --max-time 20 https://registry.npmjs.org/vite/latest | python3 -c "import json,sys; print(json.load(sys.stdin)['version'])"
```

```powershell
(Invoke-RestMethod -TimeoutSec 20 https://registry.npmjs.org/vite/latest).version
```

## Documentation (give these to the human or a cloud AI, or fetch one page)

| Topic | Address |
|---|---|
| Many languages and libraries in one place | https://devdocs.io |
| Web: HTML, CSS, JavaScript | https://developer.mozilla.org |
| Rust: the book, the standard library, any crate | https://doc.rust-lang.org/book/ · https://doc.rust-lang.org/std/ · https://docs.rs |
| Rust by example | https://doc.rust-lang.org/rust-by-example/ |
| TypeScript | https://www.typescriptlang.org/docs/ |
| React | https://react.dev/reference/react |
| Node.js | https://nodejs.org/api/ |
| Python | https://docs.python.org/3/ |
| Go | https://pkg.go.dev/std |
| Tauri (what Consilium is built with) | https://tauri.app |
| Git | https://git-scm.com/docs |
| PowerShell | https://learn.microsoft.com/powershell/ |
| Bash | https://www.gnu.org/software/bash/manual/bash.html |
| Shell script mistakes, explained | https://www.shellcheck.net/wiki/ |
| SQL (SQLite) | https://www.sqlite.org/lang.html |
| HTTP status codes and headers | https://developer.mozilla.org/docs/Web/HTTP |
| Ollama (local models) | https://github.com/ollama/ollama/tree/main/docs |
| llama.cpp | https://github.com/ggml-org/llama.cpp |

## Package search

- Rust: https://crates.io and https://lib.rs
- JavaScript: https://www.npmjs.com
- Python: https://pypi.org
- Go: https://pkg.go.dev

## Generators and testers (for the human's browser)

| Tool | Address |
|---|---|
| Regular expression tester | https://regex101.com |
| Cron schedule explainer | https://crontab.guru |
| `.gitignore` generator | https://www.toptal.com/developers/gitignore |
| Convert between JSON, TypeScript types, YAML and more | https://transform.tools |
| Types from sample JSON | https://quicktype.io |
| Browser support for a web feature | https://caniuse.com |
| Choose an open-source licence | https://choosealicense.com |
| Shell command explainer | https://explainshell.com |
| Shell script checker | https://www.shellcheck.net |
| Diagrams from text | https://mermaid.live |
| Colour contrast checker | https://webaim.org/resources/contrastchecker/ |
| CSS layout guides (flexbox, grid) | https://css-tricks.com/guides/ |

## Calculators (for the human's browser)

| Tool | Address |
|---|---|
| Maths and unit conversion | https://www.wolframalpha.com |
| Graphing | https://www.desmos.com/calculator |
| Unix time converter | https://www.epochconverter.com |
| Number bases and bit operations | https://bitwisecmd.com |
| Subnets and IP ranges | https://www.subnet-calculator.com |
| Which local model fits this computer's memory | https://huggingface.co/spaces/NyxKrage/LLM-Model-VRAM-Calculator |

For anything exact, calculate on this computer instead: see `kit-calculate-and-generate`.

## Models to run locally

- Ollama's model library: https://ollama.com/library
- GGUF model files: https://huggingface.co/models?library=gguf
