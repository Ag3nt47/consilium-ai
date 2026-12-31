# SwitchBlade

SwitchBlade is built into Consilium for Windows, macOS and Linux. Add or turn on a local model as you normally would. It can be a custom local model. No extra program, key, subscription or model download is required.

## Updates

SwitchBlade has its own updates, apart from Consilium's. The version beside its name is the engine that answers now.

- **Where from.** Connect a GitHub repository you own in **Settings → Updates**. SwitchBlade then comes from the releases of `Local-A.I.-Super-Harness` on that same account, after your GitHub sign-in confirms that you own it. Nothing is contacted before that.
- **When.** At launch and every hour while **Update SwitchBlade automatically** is on, and whenever you use **Check for updates** beside it. No restart is needed.
- **What is checked.** The file must match the checksum GitHub gives for it, start as the stated version and answer a few known questions. Otherwise it is deleted.
- **How it runs.** The newer engine is a separate program in Consilium's data folder, under `switchblade`. It gets questions and returns answers. It has no arguments beyond its mode, no environment variables, no project folder and no reason to use the network.
- **If it fails.** The engine built into Consilium answers instead, so SwitchBlade keeps working offline and without a download.

A new Consilium version may bring a newer built-in engine. The newer of the two is used.

## Three ways to use it

- Ask a local AI directly. Automatic help is on for new and existing installations. Turn it off under **Settings → Use SwitchBlade automatically with local AIs**.
- Pick **Council → Harnesses → SwitchBlade**, choose a local AI and run a task. The panel lets you add a configured pilot to the Council, turn on its model server or resume it in the current chat. Then choose **Run harness**. This works with automatic help off. The assigned pilot is saved on this computer. See [Running while the Council works](#running-while-the-council-works).
- Start a message to a local AI with **/switchblade** for one explicit request.

| Try this | What happens |
|---|---|
| What is 17.5% of 360? | Returns 63 without generating tokens. |
| Solve for x: 5x + 3 = 18 | Solves a linear equation using checked fractions. |
| Python: print(sum(range(5))) Output only. | Returns 10 from the built-in sandbox. No Python installation is used. |
| What time is 35 minutes before 00:15? | Returns 23:40 with midnight wraparound. |
| Sort these words alphabetically: lime, apple, cherry | Returns apple, cherry, lime. |
| /order test<ship,build<test | Checks the dependencies for cycles and reports whether the order is unique. |
| /json {bad} | Identifies a JSON parse error by line and column. |
| Estimate our weekly hours using [[calc: 5 * 7.5]] | Supplies a checked value with the request. |
| Debug src/cache.rs:43:11 | Points the model at line 43, column 11 and asks for a reproduction. |
| Review this function for regressions | Asks for a failing input, expected behavior and source evidence. |

The router can supply a short programming reference for a recognized concept. The local tools recognize program output, code repairs, sorting, records, logic puzzles, schedules, plans, precedence, comparisons, quantities, word problems and clocks. For a program, include the language and ask only for its output. Short Python, JavaScript and SQLite programs run in an isolated sandbox that has no files, network or clock and stops at its time and memory limits. A miss falls through to the normal model path. Use up to four `[[calc: …]]` markers to give the model checked intermediate values.

The router runs in the desktop process on fresh local requests. It skips attachments, review turns and other harnesses. It fits hints into the existing context budget. Normal chat may pass through unchanged. Hints can increase prompt processing time. There is no extra inference pass for routing. Consilium's own retries, handovers, project checks and approved command flows still use their existing settings. This feature neither grants access nor guarantees an offline conversation if you also use cloud services.

## Running while the Council works

Start a harness while the Council is working in a chat on this computer. The run joins the current turn.

- The AI you chose starts at once. If it is writing an answer, the run starts right after that answer. Everyone else carries on.
- Only that AI takes part. If it fails, no other AI takes the run over, and the other AIs are not asked to react to it.
- Messages you send meanwhile don't replace a run that is waiting.
- **Stop** ends the run together with the rest of the turn.

## Running from a linked conversation

When another computer owns the chat, choose a ready local pilot for SwitchBlade. Check the displayed project and pilot setting, then choose **Run in new local chat**. The new chat receives the harness instructions and your typed task. Normal sync settings apply. The original conversation keeps its history, files, drafts and permissions.

The new chat keeps the displayed default project even if you change the default later. Without a default project it follows the usual Chat files rules, which cap access at Edit. If you have a draft, attachments or unsaved edits, Consilium leaves you in the original chat. Open the new chat from Conversations to see the result.

## Diagnose a slow or incorrect answer

Open the work log under **Local AIs** and expand the turn. Look for the SwitchBlade route, processing time in microseconds, added characters and any diagnostic line and column. Compare these with the model's elapsed time, tokens, requests and errors. A direct result has zero model calls and is excluded from model summaries. Existing work-log privacy, retention and deletion controls apply, including the option to switch logging off. The log can include snippets of your messages and replies.

## How it ships

The [standalone project](https://github.com/Ag3nt47/Local-A.I.-Super-Harness) also offers an OpenAI-compatible proxy, a read-only project index, custom skills, a patch preview command and a comparison benchmark. Consilium embeds the same router and tools. It does not include the standalone agent's command line. It uses its own model connections, project access, memory, skill library, command approvals, edits, checks and logging. There is no second server to start or separate installation inside the app.

Consilium builds the engine from the standalone project, pinned to one commit. For an engine update, change the commit of `lash` in `src-tauri/Cargo.toml` and `version()` in `src-tauri/src/super_harness/mod.rs`, run `cargo update -p lash`, update THIRD_PARTY_NOTICES.md and the version in `src/demo.ts` and `scripts/check-council-harnesses.mjs`, then run the Rust and UI tests. A test fails if the shown version and the pinned engine differ. This changes the built-in engine. Computers with a connected repository get newer SwitchBlade releases without it.
