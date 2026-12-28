# SwitchBlade

SwitchBlade is built into Consilium for Windows, macOS and Linux. Add or turn on a local model as you normally would. It can be a custom local model. No extra binary, key, subscription, model download or update scheduler is required.

The version beside SwitchBlade comes from the running desktop engine. The **Check for updates** button in its settings checks for a Consilium release. With both automatic checks and automatic installation enabled, the app rechecks at launch, downloads a newer release and waits for active work to finish before restarting. A screen-only refresh leaves the engine version unchanged.

## Three ways to use it

- Ask a local AI directly. Automatic help is on for new and existing installations. Turn it off under **Settings → Use SwitchBlade automatically with local AIs**.
- Pick **Council → Harnesses → SwitchBlade**, choose an available cloud or local AI and run a task. This works with automatic help off. The assigned pilot is saved on this computer.
- Start a message to a local AI with **/switchblade** for one explicit request.

| Try this | What happens |
|---|---|
| What is 17.5% of 360? | Returns 63 without generating tokens. |
| Solve for x: 5x + 3 = 18 | Solves a linear equation using checked fractions. |
| Python: print(sum(range(5))) Output only. | Traces a small expression without running Python. |
| What time is 35 minutes before 00:15? | Returns 23:40 with midnight wraparound. |
| Sort these words alphabetically: lime, apple, cherry | Returns apple, cherry, lime. |
| /order test<ship,build<test | Checks the dependencies for cycles and reports whether the order is unique. |
| /json {bad} | Identifies a JSON parse error by line and column. |
| Estimate our weekly hours using [[calc: 5 * 7.5]] | Supplies a checked value with the request. |
| Debug src/cache.rs:43:11 | Points the model at line 43, column 11 and asks for a reproduction. |
| Review this function for regressions | Asks for a failing input, expected behavior and source evidence. |

The router can supply a short programming reference for a recognized concept. The local tools recognize limited forms of code traces, expression repairs, sorting, simple records, role lookup, precedence, comparisons, quantities and clocks. For a trace, include the language and request only the output. A miss falls through to the normal model path. Code never runs inside these tools. Use up to four `[[calc: …]]` markers to give the model checked intermediate values.

The router runs in the desktop process for fresh requests from the local-model chat flow or an explicit SwitchBlade harness run. It skips attachments, review turns and other harnesses. It fits hints into the existing context budget. Normal chat may pass through unchanged. Hints can increase prompt processing time. There is no extra inference pass for routing. Consilium's own retries, handovers, project checks and approved command flows still use their existing settings. This feature neither grants access nor guarantees an offline conversation if you also use cloud services.

## Diagnose a slow or incorrect answer

Open the work log under **Local AIs** and expand the turn. Look for the SwitchBlade route, processing time in microseconds, added characters and any diagnostic line and column. Compare these with the model's elapsed time, tokens, requests and errors. A direct result has zero model calls and is excluded from model summaries. Existing work-log privacy, retention and deletion controls apply, including the option to switch logging off. The log can include snippets of your messages and replies.

## How it ships

The [standalone project](https://github.com/Ag3nt47/Local-A.I.-Super-Harness) also offers an OpenAI-compatible proxy, a read-only project index, custom skills, a patch preview command and a comparison benchmark. Consilium embeds the same router and solvers. It uses its own model connections, project access, memory, skill library, command approvals, edits, checks and logging. There is no second server to start or separate installation inside the app.

For an engine update, copy the ten Rust modules (harness, exact, constraints, discrete, trace, transform, word_math, inference, quantities and reference) from src and the project LICENSE from a reviewed standalone revision to src-tauri/src/super_harness, leaving mod.rs intact. Update the pinned revision in THIRD_PARTY_NOTICES.md and run the Rust and UI tests. The engine fingerprint covers these sources. Consilium's normal full installer and automatic update process deliver each reviewed copy.
