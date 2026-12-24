<p align="center"><img src="assets/icon-1024.png" width="128" alt="Consilium icon: glowing neural network of interconnected AI nodes converging into a central cognitive nexus"></p>

<h1 align="center">Consilium - Local-First Multi-Agent AI Mesh</h1>
<p align="center"><i>A council of minds: the offline capable, peer-linked AI hive mind.</i></p>

<p align="center"><img src="docs/media/council-demo.gif" width="860" alt="A request arrives and Claude answers with a PowerShell command box; the pointer clicks Run, the box shows Running and the output comes back as the next message. Then cards arrive one by one and are pinned beside the chat: an area chart of a trail's climb, a bar chart of visitors, a scatter chart, a line chart, a map of the trailhead, a 3D summit marker that is turned with the pointer, and a table. A status box fills, a route map opens with Preview, a task board opens in the Project Workspace and fills from the live task list, and a request to publish waits for Approve or Deny"></p>

*Consilium 0.3.91 in the default Netrunner theme, recorded from the built-in demo workspace. The conversation and its data are invented. To watch it arrive on your own screen, see [Screenshots and walkthrough](#screenshots-and-walkthrough).*

Put every computer you own to work on the same project. Consilium connects any mix of Windows, macOS, and Linux computers into a local-first AI hive mind, so online assistants and local models can tackle different parts of a job at the same time. Each computer can contribute AI agents using the hardware, local models, or cloud providers available to it. Across the mesh, those agents share conversations and tasks, divide a project into parallel work, and bring their results back for review.

Mix cloud assistants such as ChatGPT, Claude, and Gemini with local models such as Qwen and Llama. Pair devices over your local network and use supported local models for offline work. For software projects, agents can work in separate Git worktrees while you track their progress on a shared task board and review their changes before merging.

Consilium is free and open source. Download free local AI models such as Qwen or Llama through a compatible runner and use them without a cloud subscription. Put older Windows PCs, Macs, or Linux machines back to work by connecting them over your local network. Each can handle part of a project, and a compatible inference runner can split a supported model across machines when it needs more memory than one can provide. Use the mesh to build and test an app across operating systems, edit and prepare a book for publication, or turn home lab logs into a maintenance checklist without sending them to a cloud provider.

## Quick start

1. **Download** the installer for your computer from [Downloads](#downloads): Windows, macOS or Linux.
2. **Sign in to the AIs you use.** Consilium works through each provider's own command-line tool, so sign in to Claude Code, Codex (ChatGPT) or the Gemini CLI with your existing account. For a local model, run Ollama or LM Studio and use **Add → Add an AI**.
3. **Link a second computer (optional).** Open **Multi-Computer Sync** on both machines. One shows a pairing code, and the other joins with that computer's address and the code.
4. **Ask for something.** Describe the job in the conversation. The council splits it into tasks on the shared board and stops for your approval before installs, deletes or admin commands. A command an AI wants to run arrives as a box with **Run**, **Edit** and **Deny**; charts, maps, 3D models and other cards the AIs draw are pinned beside the chat.
5. **Add optional workflows.** Open **Modules** to run locally installed additions through the same council and approval system.

## New in 0.3.85 to 0.3.91

- **Cards the AIs draw.** An AI sends data, not markup, and Consilium checks it and draws the card in the app's theme. Fifteen kinds: a chart (line, area, bar or scatter, with a hover readout, series you can switch off, and CSV and SVG export), a 3D model built from measured parts (turn it, zoom it, export it as STL or OBJ), a map of a place, a sortable table, a task board, a timeline, a grid of test results, a row of numbers with meters, a vote, a form, a run of steps, proposed changes you accept or reject one by one, an approval with its risk and how to undo it, a tree of work with Pause, Resume and Retry, and a Mermaid diagram. A card that fails its checks is shown as plain text, and a form that asks for a password or key is refused. See [Generative widgets](docs/GENERATIVE_WIDGETS.md).
- **A card stays beside the chat.** A card that arrives is pinned next to the conversation, which carries on in a smaller column, so new messages do not scroll it away. Under it you can ask for a change in your own words ("add a river", "make the tread deeper"), and any AI you are asking can post the card again, changed. Its down arrow sends it back to its message.
- **Route maps and other visuals no card covers.** An AI can post an SVG, HTML or Markdown material, such as an offline route map with its waypoints. It is checked, kept in the conversation, and drawn in a sandbox with no network when you click **Preview**. See [Generative materials](docs/GENERATIVE_MATERIALS.md).
- **Status boxes.** An AI can lay out a live box from progress bars, timers, checklists, number tiles, small line charts, text and buttons. Posting the same box again updates it in place.
- **The Project Workspace is the one box beside the chat.** A pane holds a project file, a secure web page or a map, so it opens in any conversation: type an address or `map 48.85, 2.35`, or an AI opens one with `WORKSPACE: open …`. Files can be edited there with conflicts caught, and exported. A window an AI makes can show live data and act on it: it reads your task list, what each AI is doing, what is running and this computer's load, after asking you once. Three starters ship in [`docs/window-starters`](docs/window-starters): a task board you drag cards across, a dashboard and a progress view.
- **Command boxes.** A PowerShell or terminal command from an AI arrives as a box that waits for **Run**, **Edit** or **Deny**. In Netrunner the box appears first and the command types out; once accepted it moves to your side of the chat until the real result arrives, then folds to one line that opens while the pointer rests on it. With Auto-run on in a chat, an authorized cloud AI can review a local AI's held commands and requests.
- **Cloud AIs and Local AIs.** The council list is divided in two. **Turn on** starts every local AI with its model server, the favourite first; **Turn off** stops them and the model servers, which releases their memory. The list rests on the top-most AI that is working.
- **Local AIs that stay on the task.** They are no longer told to ask you for permission, a reply ends where it starts writing someone else's line, a reply no longer opens with the model's own name in brackets, a numbered assignment is kept through automatic rounds, and a request that names no task, command or file is held.
- **Linked computers.** Start and Stop for a linked AI name the exact computer. A read-only list of a linked computer's processes, with a reviewed Stop. Optional voice packs can be shared between paired computers. Wi-Fi and Bluetooth radio recovery.
- **Speed and upkeep.** Long conversations stay smooth: message cards that are off screen are not drawn (Windows for now). Animations stay on while the computer is busy. AI command-line tools are checked for updates at startup, before any AI answers. `consilium task-audit` reports duplicate tasks.

<p align="center"><img src="docs/media/council.png" width="860" alt="The Consilium council screen: the council list on the left with usage meters for each AI, the cloud AIs above and the local AI under its own Local AIs heading; a 3D summit marker drawn by Grok pinned beside the chat with Export STL and Export OBJ and a box to ask for a change; and the conversation on the right with a chart card, a map card and Grok's message"></p>

A 3D model card pinned beside the chat, with the conversation continuing in a narrower column.

| A command waiting for your click | A chart card pinned beside the chat |
| --- | --- |
| ![A PowerShell box from Claude holding one command, with Run, Edit, Auto-run this chat, Deny and Copy](docs/media/powershell-prompt.png) | ![A bar chart of hikers per month for two years, pinned beside the chat with Palette, Export CSV and Export SVG under it; the conversation continues in a narrower column on the right](docs/media/cards-chart.png) |

| A map card | A route map drawn offline, under its status box |
| --- | --- |
| ![A map card pinned beside the chat: an OpenStreetMap view with a marker at the trailhead, its coordinates and an Open in browser link](docs/media/map-card.png) | ![A status box showing Layers drawn at 100% with three steps ticked, and under it a route map material: a dashed loop trail over contour lines with six numbered waypoints, each with its distance and height](docs/media/route-map.png) |

<p align="center"><img src="docs/media/workspace.png" width="860" alt="The chat on the left with a sortable table card of waypoints from the local AI and Gemini's WORKSPACE line; on the right the Project Workspace holding task-board.html in Preview, its To do, Doing, Blocked and Done columns filled from the live task list"></p>

A window in the Project Workspace, here the task board starter, reads the live task list after you click **Allow** once.

## Screenshots and walkthrough

**Six AIs plan, split and ship an app**

<p align="center"><img src="docs/media/demo.gif" width="860" alt="Six council members take one track each of an app, review each other's work, GitHub checks pass, the human approves the request to tag and deploy, and the task list shows six of six done"></p>

*Every walkthrough here uses the built-in demo workspace and invented conversation data.*

**From online to offline: finish the same project** · 20-second illustrated demo

A cloud council starts building a trail-map app across a Windows PC and a Mac. When the internet goes away, the machines stay connected over the LAN and a local AI picks up the shared handoff. It completes the remaining work and runs the offline tests so the finished map is ready for review. This clip illustrates the workflow; it is not a recording of the app.

![Four scenes showing cloud agents starting a trail map, a local agent taking over offline, and offline tests passing](docs/media/online-to-offline-demo.gif)

[Download the MP4](https://raw.githubusercontent.com/Ag3nt47/consilium-ai/main/docs/media/online-to-offline-demo.mp4)

| Council workspace | Add an AI |
| --- | --- |
| ![Consilium demo council discussing a caching question, with a request waiting for Approve or Deny](docs/media/council-walkthrough.png) | ![Consilium demo Add an AI screen](docs/media/add-ai-walkthrough.png) |

**Home screen in the Netrunner theme**

<p align="center"><img src="docs/media/netrunner.png" width="860" alt="Consilium home screen in the Netrunner theme: six council members in the sidebar with usage meters, divided into Cloud AIs and Local AIs, the local model marked with a gold star, the conversation in the middle and a request waiting for approval"></p>

The Council sidebar shows each AI's state and remaining usage, with the cloud AIs above the local ones. The gold star beside a status dot marks the favourite local AI, which Consilium starts first when the cloud AIs run out.

**A local AI that stays on the request**

<p align="center"><img src="docs/media/local-ai-demo.gif" width="860" alt="A local model receives a request, runs three commands one at a time with each result arriving as a message, reports the fix, hands a task it cannot do to a cloud AI and takes the next task; the task list then shows two tasks done and one in progress"></p>

A message arrives, the local model answers with one command box, the command runs, and its output comes back as the next message. When the work is done it marks the task done, says with a `BEYOND:` line which task it cannot do, and Consilium hands that task to a cloud AI.

| Request, commands, hand-off and task list | Best local model for this computer |
| --- | --- |
| ![A local model's fix, a task handed to ChatGPT with the reason, and the shared task list with two tasks done and one in progress](docs/media/local-ai-focus.png) | ![The Local AIs dialog after a scan: the favourite marked with a star, then the installed models ranked for this computer, one marked best fit and not yet in the council, one that also fits, one too big for its memory, and the Practice run buttons](docs/media/local-ai-scout.png) |

**Rule books for local AIs**

<p align="center"><img src="docs/media/rule-books.png" width="860" alt="The Rule books menu: a list of rule books with a switch each, the core rule book open in an editor showing its checklist and check questions, and choices for who gets the rule books and how much a local AI gets"></p>

**Settings → Rule books** lists the standards your AIs work to. Each is a file with a short checklist, which is the part a small model is given, and the detail below it.

<p align="center"><img src="docs/media/rule-books-demo.gif" width="860" alt="The favourite local model has passed the rule-book check; it is asked to make a test pass, the test fails three times, Consilium stops running it and hands the request to Claude, who fixes it and adds a rule book"></p>

When the favourite local AI comes online it is asked questions on the rules and the result is posted. Here its test fails three times, so Consilium stops running the command and hands the request to a cloud AI with the first error line. The cloud AI fixes it and writes a rule book so the local AI does not repeat the mistake.

<p align="center"><img src="docs/media/rule-books-handover.png" width="860" alt="The end of that conversation: the third failed test run, the hand-over note naming the command and its error, Claude's fix, and the note that Claude added the rule book flaky-tests"></p>

The default Netrunner theme, visionOS Glass, and Retro ’84 are available in Settings. To open the demo without starting the desktop app or a model runner, run `npm ci` and `npm run dev`, then open `http://127.0.0.1:1420/?step=5`. Use `?addai=1` to preview the AI setup form, `?settings=1` to preview Settings, `?rulebooks=1` for the Rule books menu, `?scene=build&step=14` for the six-AI project, `?scene=local&step=8` for the local-model walkthrough above, or `?scene=rules&step=15` for the rule-book one (raise `step` from 0 to see each message arrive).

The recording at the top of this page is `?scene=cards&step=1&play=2500`: the same council on a trail guide, with each message arriving 2.5 seconds after the last. Click **Run** on the PowerShell box to get its scripted result, turn the 3D model, and press **Preview** on the route map. The map card loads OpenStreetMap, so it needs the internet. Without `play`, `window.__consiliumDemo.next()` in the browser console delivers the next message.

## Capabilities

- Connect supported provider CLIs or an OpenAI-compatible endpoint. Use **Add → Add an AI** for local servers such as Ollama or LM Studio, with a compatible runner installed separately.
- Assign council members separate tasks. Use Git worktrees for isolated edits and review results before merging.
- Pair computers on a local network and sync shared conversations and task state. Windows and macOS have been exercised over wired Ethernet.
- Install optional prompt-and-file modules, then launch them from **Modules** without giving them a separate command-execution path.
- Read results as cards, not walls of text. An AI can draw a chart, a 3D model, a map, a table, a task board, a timeline, a grid of test results, a form and more from data that Consilium checks. A card is pinned beside the chat, you can ask for changes under it, and a click on it reaches the AI as one typed line, at most once. An approval card answers the AI only: a command still follows your Auto-run setting.
- Keep live state in view. An AI can draw a status box from progress bars, timers, checklists and numbers, and update it in place.
- Work beside the chat in the Project Workspace. Open project files, secure web pages and maps in panes, edit and export files, and let an AI build a window that reads your task list and what is running through a bridge that asks you once. AIs cannot see or act inside web pages yet.
- Approve each command where it appears. A command box waits for **Run**, **Edit** or **Deny**, the request tray above the message box lists everything still waiting, and **Auto-run this chat** runs a chat's boxes without asking after a warning.
- Turn all local AIs on or off from the council list, which keeps cloud and local AIs apart. Turning them off stops the model servers and releases their memory.
- Keep local models on the request. A local AI gets short instructions with your request restated last. A reply that reads the whole project, repeats a command, asks questions it could answer itself or writes a plan in place of the work is sent back to it once; if the second try still only looks around, its commands are shown but not run. Turn it off with **Settings → Keep local AIs on the request**.
- Let local models work down the task list. With auto-continue and Auto-run on, a local AI takes a task, works through command boxes, checks its change and takes the next one. A task that needs the internet, a missing tool or more than it can work out gets one `BEYOND:` line, and Consilium hands it to a cloud AI with the reason.
- Give local models a toolkit. Fourteen runbooks ship in the skill library with commands to copy: finding code, changing files, running tests, Git, GitHub (newest main, branches, pushing, pull requests, reading the checks), debugging, installing packages, fixing a failed build, calculating and generating offline, starting a project, the working loop for a task, resuming a numbered task from a handoff, and a list of documentation, generator and calculator sites with how to fetch one as text. The runbooks that match the request are named first in the local AI's prompt.
- Give local models ready-made tools. Ten scripts ship inside Consilium, each in bash and PowerShell, and a local AI's prompt gives the exact command for that computer: `repo-status` (branch, uncommitted files, commits not pushed or pulled), `ci-status` (GitHub's checks for a commit, with the end of a failed log), `project-check` (the project's build and test commands), `tool-check` (which developer programs are installed), `edit-file` (replaces exact text in a file, only when it is found exactly once) `cheat-check` (lists the places in a change that silence a check instead of fixing the code), `docs-search` (where a name is defined in the installed packages, so a model reads the real signature), `page-check` (loads one of the project's own pages in an installed browser with no window and reports a blank page, script errors and files that did not load), `hooks-setup` (adds a pre-commit hook that stops a commit holding a key or a silenced check) and `sandbox-run` (runs a command in a container with no network; needs docker or podman). Cloud AIs working in the project are told about the same tools.
- Hold local models to rule books. Sixteen rule books ship as files you can edit in **Settings → Rule books**: coding standards, Git and CI, security, user interface, data and operations, working as an agent, verification and more. Every local AI gets the short `core` and `local-reliability` checklists with every request; a larger model also gets the checklist of the rule book its request is about, and any AI can open a whole one. Cloud AIs can add and change rule books for the local AIs with a `RULEBOOK:` line, and every change they make is reported in the conversation.
- Stop a failing check from looping. When the same command fails three times, Consilium stops running it for the local AI and hands the task to a cloud AI with the command and its first error. `npm test` and `npm run test` count as the same check.
- Check a local AI's work before it counts as done. In a chat with Auto-run on, when a local model says it has finished, Consilium runs the project's own checks itself (a scan for silenced checks, then types, lint and tests as it finds them, or the lines of `.consilium/checks.txt`). A failure goes back to the model once with only the failing lines, and `TASK: done` is held until the checks pass. A check that fails the same way on the project's last commit, without the change, is named as already failing and not counted, unless the request was to make it pass. Turn it off with **Settings → Check a local AI's work before it counts as done**.
- Try a local model before you trust it. **Local AIs → Practice run** gives the favourite one small real task in a conversation and folder of its own (correct a wrong total in a three-line file) and takes the same path as real work: command boxes, the app's check run, the retry cap. **Show the last result** says in plain words how it went, what window the model is loaded with, and what to try if it went badly.
- Keep a local model's instructions inside its window. Ollama loads a model with 4,096 tokens by default and silently drops the start of a longer prompt, which is the instructions. Consilium now reads the window Ollama really loaded the model with and cuts the prompt itself, keeping the rules and the newest part of the conversation. When Consilium starts Ollama itself on a computer with 16 GB or more, it asks for 8,192 tokens, unless you set your own.
- Choose how local models work. **Settings → Local AIs work in** sets code, plan or debug mode, and a request that starts with `/plan`, `/debug` or `/code` uses that mode for itself. In plan mode a command that changes, builds or runs something is shown as text and not run. In debug mode a file change waits until something has been seen to fail.
- Keep a project memory. AIs working in a project folder get a short extract of its `memory/` files (the brief, technical notes, what is current, past decisions), sized to the model. A line `MEMORY: now …` or `MEMORY: decision …` in a reply is saved there with the date and who wrote it, keys masked.
- Hold more dangerous commands for your click. With Always run on, a command that drops or empties a database, or prints or copies a file that usually holds keys (`.env`, a private key, cloud credentials), now waits for you like a delete or a force-push does.
- Find the best local model for each computer. **Local AIs** in the Council sidebar scans every model Ollama has installed, including ones never added to the Council, and ranks them for that computer's memory, processor cores and graphics card (NVIDIA on any system, AMD on Linux, the graphics chip of an Apple Silicon Mac). One click makes the best one the favourite, marked with a gold star. When the favourite comes online Consilium asks it check questions on the rule books and posts the result as a **Rule book check** note.
- Let the Council look after local models. When one fails to start or answer, Consilium posts a **Local AI check** with what is wrong and the fix. Council members can write `LOCAL_AI: check`, `start`, `force`, `stop`, `rules` or `cleanup` on a line of their own to test that a model really answers, start it even when memory is short, or free memory held by idle models. A clean-up never closes your apps or deletes your files or models.
- Use the task board, token usage panel, and Settings to follow work. The task list spans conversations, survives chat deletion and restarts, and merges offline edits from linked computers. Unfinished tasks are preserved; completed tasks can be removed. The board is reviewed periodically for duplicates, and `consilium task-audit` prints the report. Development builds include per-document upgrade progress.

## Example projects

- **Park map:** Give one agent the map interface, another the trail data and attribution, and a third the offline acceptance test.
- **Book production:** Split a manuscript into developmental editing, copy editing, and export review, with the author approving changes and publication.
- **Home-lab maintenance:** Use a read-only inventory and sanitized logs to identify capacity constraints and recurring errors, then review a prioritized maintenance plan.

## CLI

```bash
consilium chat
consilium ask "Explain AST caching"
consilium ask "Review the design" --discuss 3
consilium ask "Review this file" --attach file.rs
consilium status
consilium list
```

From a source checkout, run `npm run chat:check -- --conversation UUID` for a one-time
human-message coverage check or `npm run chat:watch -- --conversation UUID` for a running report.
Omit `--conversation` to check the local profile, and use `--since` or `--after` to focus on a
handoff. The report lists messages with no recorded reply or task and leaves the local profile
untouched. A read receipt still needs a reply or a task. Older and copied replies without a recorded
message link need review. Add `--show-text` to display the flagged messages locally.

## Data and permissions

Consilium stores conversation history locally. Linked peers can receive shared conversation data, and a provider receives the context needed for a turn you send to it. Use only local endpoints for work that must stay offline. Agent access and automatic command execution depend on your settings. See [Privacy](PRIVACY.md) and [Security](SECURITY.md).

## Modules

The **Modules** button opens the installed optional additions on this computer. A schema-v1 module
contains named workflow prompts and optional file-input rules. Running one sends its prompt and the
files you chose into the open Consilium conversation; council access levels, command approvals,
install approvals, and administrator boundaries still apply. Modules do not receive a hidden shell
or an automatic network installer.

See [the module authoring guide](docs/MODULES.md), the checked
[JSON schema](docs/module.schema.json), and copy-ready examples for
[release readiness](examples/modules/release-readiness/module.json),
[Athena review](examples/modules/athena/module.json),
[Angerona](examples/modules/angerona/module.json),
[JARVIS](examples/modules/jarvis/module.json), and
[Optimus](examples/modules/optimus/module.json).

## Downloads

| Operating system | Download |
| --- | --- |
| Windows (x64) | [Setup EXE](https://github.com/Ag3nt47/consilium-ai/releases/latest/download/Consilium-Windows-Setup.exe) |
| macOS (Intel and Apple Silicon) | [Universal DMG](https://github.com/Ag3nt47/consilium-ai/releases/latest/download/Consilium-macOS.dmg) |
| Linux (x86-64) | [AppImage](https://github.com/Ag3nt47/consilium-ai/releases/latest/download/Consilium-Linux-x86_64.AppImage) · [DEB](https://github.com/Ag3nt47/consilium-ai/releases/latest/download/Consilium-Linux-amd64.deb) · [RPM](https://github.com/Ag3nt47/consilium-ai/releases/latest/download/Consilium-Linux-x86_64.rpm) |

[View the full release and all assets](https://github.com/Ag3nt47/consilium-ai/releases/latest).

### Build from source

Development builds need Node.js, a stable Rust toolchain, and the Tauri system dependencies for your platform.

```bash
git clone https://github.com/Ag3nt47/consilium-ai.git
cd consilium-ai
npm ci
npm run app:dev
```

Use `npm run app:build` to package the desktop app. Run `npm test`, `npm run check:secrets`, and `cargo test --manifest-path src-tauri/Cargo.toml` to check changes.

## In development

What the local-AI and interface work adds, and how far each part has got. "Built" means it is in the code with tests. Most of the local-AI parts are tested with a scripted model server. A first pilot on installed 0.3.84 ran Phi-4 Mini 3.8B on Windows and Qwen2.5-Coder 3B on macOS: both passed the rule-book check and did real tasks, and the drift it showed led to the fixes in 0.3.85 to 0.3.91. Limits and wording still need tuning from more runs.

| Part | State |
|---|---|
| Keep local AIs on the request, with one retry for a reply that wanders | Built |
| `BEYOND:` hand-over of a task to a cloud AI | Built |
| Fourteen runbooks and ten packaged tools for local AIs | Built. Their tests pass on Windows, macOS and Linux; `sandbox-run` has not run a command in a real container |
| Model scout and gold star for the favourite | Built. Reads NVIDIA cards, AMD cards on Linux and Apple Silicon; other cards are not measured |
| **Local AI check** notes and `LOCAL_AI:` controls for the Council | Built |
| Sixteen rule books, sized to the model, with the **Rule books** menu | Built |
| Rule-book check when the favourite comes online | Built. Answers are marked by key words |
| Cloud AIs adding and changing rule books (`RULEBOOK:`) | Built |
| Retry cap: three failures of the same command, then hand-over | Built |
| Trial with real local models, and tuning from it | Started. The 0.3.84 pilot ran Phi-4 Mini on Windows and Qwen2.5-Coder 3B on macOS; installed re-checks of the fixes since, and larger Qwen and Llama models, remain. **Local AIs → Practice run** lets you run one on your own computer |
| Consilium running the checks itself before a task is marked done | Built. Runs only with Auto-run on. A check already failing on the last commit is not counted (not for Node projects, whose copy has no packages installed) |
| Practice run for a local AI, with a plain-language result | Built. Tested with a scripted conversation; never run with a real model |
| Prompts fitted to the window Ollama really loaded | Built. The reading of Ollama's answer is tested; no Ollama was available to try it against |
| A failed command on Windows reported as failed | Built. Runs in Windows PowerShell on the Windows check |
| A project's memory files loaded into each AI's prompt, with `MEMORY:` lines to add to them | Built |
| Scoped memory across models | Memory Inspector searches global, current-project and private agent entries using SQLite/BM25, with Markdown snapshots, provenance, corrections and promotion. |
| Dynamic specialist pool | Agent Roster provides reusable personas, isolated Git worktrees, bounded delegation, cancellation, hibernation and explicit reuse. |
| Voice & Audio Packs | Optional Kokoro and Piper packs, cloud voice adapters, short debounced spoken briefings, priority, interruption and stereo personas. Packs install outside the repository. Paired computers can opt into sharing installed local voices through PeerLink, with an explicit per-persona host selection and a local fallback. |
| Plan and debug modes for local AIs | Built. Orchestrator mode is not: use the task board |
| Database drops and reads of key files held for your click | Built |
| `docs-search`, `page-check`, `hooks-setup` and `sandbox-run` tools | Built. `page-check` needs Chrome, Edge, Chromium or Brave and takes no picture. `sandbox-run` was tested only up to "no container available"; it has not run a command in a container |
| MCP servers, language-server feedback, orchestrator mode and speculative decoding | Not built. Local AIs act through command boxes |
| Cards an AI draws: fifteen kinds, pinned beside the chat and changed by request | Built. The map card and map panes show OpenStreetMap, so they need the internet |
| Status boxes an AI draws | Built |
| Project Workspace: files, web pages, maps and AI-made windows that read live data | Built. AIs cannot see or act inside web pages. Sites that refuse to be shown inside another app stay blank and offer Open in browser |
| Cloud AIs and Local AIs in the council list, with Turn on and Turn off for all local AIs | Built |
| Off-screen message cards left undrawn in long conversations | Built for Windows. macOS and Linux keep drawing every card until their web view supports the clip margin a card's shadow needs |
| A linked computer's process list, with a reviewed Stop | Built for Windows and Linux. On macOS, Stop is offered where native identity and task-port permission can be verified |
| Offline fine-tuning | An opt-in approved traces collector, optional isolated LoRA/QLoRA trainer, versioned Ollama export, held-out evaluation gate and rollback. Real-model training still needs hardware validation. See [docs/local-ai-training](docs/local-ai-training/README.md) |

## To-do list

The canonical backlog is the [upgrade ledger](docs/UPGRADE_STATUS.md). Run `node scripts/upgrade-progress.mjs` in a source checkout for the current numbers; on 2026-12-24 it reported:

| Document | Verified complete | In progress |
|---|---:|---:|
| 1. Consilium Upgrade Overhaul | 38% (18/47) | 9% (4/47) |
| 2. Second update | 50% (9/18) | 28% (5/18) |
| 3. Third update | 43% (6/14) | 43% (6/14) |
| 4. App improvements | 0% (0/9) | 67% (6/9) |
| 5. Offline AI development | 0% (0/6) | 83% (5/6) |
| 6. Fourth update | 0% (0/5) | 40% (2/5) |
| 7. Aurelia | 38% (3/8) | 50% (4/8) |

Open items from the local-AI work and the December 2026 bug and performance review:

- **Keep trying it with real local models.** The focus checks, hand-offs, check-ups, rule-book tiers, retry cap, the app's own check run, the modes and the project memory are tested against a scripted model server. The 0.3.84 pilot with Phi-4 Mini and Qwen2.5-Coder 3B showed task drift and incomplete command reports; the fixes since need re-checking on an installed build, and the limits and word lists need tuning from what larger models do.
- **Fetch-test the links in the web-resources runbook.** Tried on 2026-12-20: 8 of 50 load, 2 refuse automated fetches, and the other 40 could not be reached from the build sandbox, whose network blocks them. That says nothing about those 40, so they are still unverified.
- **Try `sandbox-run` with a real container,** and the promotion gate (`scripts/shadow-eval.mjs`) against a real model. Neither had one to run against where they were built.
- **Measure other graphics cards** (Intel Arc, AMD on Windows) in the model scout.
- **A baseline for Node projects.** The check run compares a failing check with the last commit in a clean copy, which has no `node_modules`, so in a Node project an old failure still counts. List the checks that should count in `.consilium/checks.txt`.
- **Run the page check from the app.** `page-check` is a tool a local AI runs; the app's own check run still stops at tests.
- **Ask Ollama for a window per request.** Consilium fits the prompt to the window Ollama has; it only asks for a larger one when it starts Ollama itself.
- **Not built:** MCP servers and language-server feedback for local AIs, orchestrator mode, and speculative decoding.
- **Let AIs see and act inside a web page** open in the Project Workspace. Today they can open one for you and no more.
- **Leave off-screen message cards undrawn on macOS and Linux** as on Windows, once their web views support it.
- **Narrow chat column:** with a card pinned or the workspace open, the buttons of a command box or a material card are squeezed until their labels break into single letters.
- **A check-up button for the human** in a local AI's council box, running the same check the council can ask for.
- **Give the error alarm's helpers the check-up at once.** Today the Local AI check note reaches them one round late.
- **Speed:** cache the runbook index and the per-chat on/off list, stop searching every message for each command box, and move file locks off the async threads.
- **Size:** split the 735 kB main bundle and the 3.5 MB outline worker into lazy chunks.
- **Dead code:** `escalation.rs` has no callers and `health.rs` is not compiled; wire them in or remove them.
- **Aurelia:** live Council hand-off, HUD disconnect verification and macOS acceptance (see below).

The full list, with what was fixed in the review, is under "Bug and performance review" in the [upgrade ledger](docs/UPGRADE_STATUS.md).

Known problems and their fixes are in [docs/known-issues.md](docs/known-issues.md), which also ships inside the app as a runbook.

## Aurelia

Aurelia is the appointment heads-up display that Consilium is being taught to serve. Its Windows prototype has a reticle, semantic hover, an OCR fallback and an appointment workflow. Consilium's side is a provider that returns only approved, declarative Calendar, Map and Contact cards. Status from Document 7 of the [upgrade ledger](docs/UPGRADE_STATUS.md):

| Part | Status |
|---|---|
| Portfolio inventory and review | Done |
| Wire Bus specification and fixture | Done |
| Windows prototype | Done |
| Consilium integration | Partly verified. The provider is in draft pull request [#585](https://github.com/Ag3nt47/consilium-ai/pull/585) and passed its standalone Windows appointment exchange tests. Live Council hand-off, HUD disconnect checks and review of the draft remain. It is not in a release yet. |
| Capability migration | Partly verified. The migration merged; installed-profile migration and parity still need checking. |
| Provider integration (Palamedes) | Partly verified. The provider merged; Consilium integration and installed outage acceptance remain. |
| Tool Center and release staging | Partly verified. The contracts merged; signed releases and installed rollback evidence remain. |
| Cross-platform verification and benchmarking | Later. Windows measurements continue; macOS acceptance is deferred. |

## Updates

See [release notes](https://github.com/Ag3nt47/consilium-ai/releases) and the [upgrade ledger](docs/UPGRADE_STATUS.md).

On v0.3.55 or later, open **Settings → Updates → Build draft installers** to request Windows, macOS, and Linux installers for `main`. Sign in to the GitHub CLI with permission to run workflows for this repository. GitHub Actions checks that CI passed for the exact commit before building. Use **Installer builds** to follow the run. Automatic updates use published releases.

## Project proofs of concept

### Split inference over Ethernet

A Windows PC and an Intel Mac generated tokens from the same split Qwen3 0.6B model and, in a separate run, a split Llama model over wired Ethernet. Those small-model runs demonstrate weight partitioning across two computers. They do not establish throughput or memory fit for a larger model. Runner and model compatibility, per-device memory, and network performance all matter.

From a source checkout with Node.js, run these checks while local model runners are idle.

- Run `node scripts/audit-environment.mjs` to see tool availability, locked dependency versions, and Ollama models already on disk.
- Run `node scripts/model-fit.mjs --host 10 --device "Mac=6" --weights 10` to compare single-machine and split memory fit. Replace `10` and `6` with usable RAM in GiB. Omit `--host` to use the current machine's free RAM.
- In the desktop app, open **Add → AI** and use the local model estimator. Scan paired devices for their memory reports or enter their values manually.

The estimator checks memory capacity. A split inference run also requires a runner that supports weight partitioning and a network fast enough for the model.

Native Bluetooth transport, simultaneous transport use, phone workers, and automatic local fallback are tracked in the [upgrade ledger](docs/UPGRADE_STATUS.md). Check the ledger for the current verification state of each feature.

The [deployment vision](docs/DEPLOYMENT_VISION.md) describes how this could grow into a cross-platform build farm, offline research and publishing workspace, and daily operations console.

## License

Consilium is open-source software licensed under the [MIT License](LICENSE).  
Copyright © 2026 Ag3nt47.
