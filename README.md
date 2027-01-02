<p align="center"><img src="docs/media/consilium-intro.gif" width="860" alt="Consilium, a council of minds: six coloured points fly in, link into a hexagon and become the Consilium icon, a glowing network of AI nodes around one centre; the name is written beside it, then the words cloud, local, offline and synced"></p>

<h1 align="center">Consilium - Local-First Multi-Agent AI Mesh</h1>
<p align="center"><i>A council of minds: the offline capable, peer-linked AI hive mind.</i></p>

<p align="center"><img src="docs/media/council-demo.gif" width="860" alt="A fast tour of Consilium. Cards are drawn in the chat and pinned beside it: a line chart, a map, a timeline, a 3D weather station that is turned with the pointer, and a dashboard. A command box runs and reports Succeeded, and a proposed change is accepted. A film goes from pencil storyboard to finished shots. Then the council's shared task board, the SwitchBlade harness being given a local AI as its pilot, the Project Workspace beside the chat, and the GlassOS and Retro '84 themes"></p>

*Consilium 0.5.9, recorded from the built-in demo workspace. The conversations and their data are invented.*

Consilium puts several AIs to work on one project, on every computer you own. Cloud assistants such as ChatGPT, Claude and Gemini and local models such as Qwen and Llama share one conversation and one task board. They split a job into parallel work, run commands only with your approval, and bring the results back for you to review.

It is free, open source and local-first. Conversation history stays on your computers, linked Windows, macOS and Linux machines sync over your own network, and local models keep working when the internet is gone.

**Contents:** [Quick start](#quick-start) · [Downloads](#downloads) · [Demo projects](#demo-projects) · [What it does](#what-it-does) · [Inside the demo projects](#inside-the-demo-projects) · [Tour](#tour) · [Command line](#command-line) · [Modules](#modules) · [Data and permissions](#data-and-permissions) · [Build from source](#build-from-source) · [Project status](#project-status)

## Quick start

1. **Download** the installer for your computer from [Downloads](#downloads).
2. **Sign in to the AIs you use.** Consilium works through each provider's own command-line tool, so sign in to Claude Code, Codex (ChatGPT) or the Gemini CLI with your existing account. For a local model, run Ollama or LM Studio and use **Add → Add an AI**.
3. **Ask for something.** Describe the job in the conversation. The council splits it into tasks on the shared board and stops for your approval before installs, deletes or admin commands.
4. **Link a second computer (optional).** Open **Multi-Computer Sync** on both machines. One shows a pairing code, and the other joins with that computer's address and the code.

## Downloads

| Operating system | Download |
| --- | --- |
| Windows (x64) | [Setup EXE](https://github.com/Ag3nt47/consilium-ai/releases/latest/download/Consilium-Windows-Setup.exe) |
| macOS (Intel and Apple Silicon) | [Universal DMG](https://github.com/Ag3nt47/consilium-ai/releases/latest/download/Consilium-macOS.dmg) |
| Linux (x86-64) | [AppImage](https://github.com/Ag3nt47/consilium-ai/releases/latest/download/Consilium-Linux-x86_64.AppImage) · [DEB](https://github.com/Ag3nt47/consilium-ai/releases/latest/download/Consilium-Linux-amd64.deb) · [RPM](https://github.com/Ag3nt47/consilium-ai/releases/latest/download/Consilium-Linux-x86_64.rpm) |

All files and release notes are on the [releases page](https://github.com/Ag3nt47/consilium-ai/releases/latest). Automatic updates use published releases. The [changelog](CHANGELOG.md) lists what each version changed.

## Demo projects

Seven projects, each showing a different use for Consilium. They use the built-in demo workspace and invented data, and [most of them you can play yourself](#run-the-demo-yourself).

| | Project | Use | What it shows |
| --- | --- | --- | --- |
| <a href="#one-prompt-to-a-short-anime-film"><img src="docs/media/anime-still.jpg" width="240" alt="Emi and Pico the star in a frame of the anime film"></a> | [**A short anime film**](#one-prompt-to-a-short-anime-film) | Film and animation | Story, characters, storyboard, acting, sound and music, saved as one video |
| <a href="#one-prompt-to-an-animated-3d-t-rex"><img src="docs/media/trex-island.jpg" width="240" alt="The T. rex roaring on a beach"></a> | [**An animated 3D T. rex**](#one-prompt-to-an-animated-3d-t-rex) | Game art | A jointed, textured model with seven animations and sound, saved as glTF |
| <a href="#six-ais-plan-split-and-ship-an-app"><img src="docs/media/netrunner.png" width="240" alt="Six council members at work in the Netrunner theme"></a> | [**An app, planned and shipped**](#six-ais-plan-split-and-ship-an-app) | Software | Six AIs take a track each, review each other and wait for your approval to release |
| <a href="#cards-commands-and-the-workspace"><img src="docs/media/council.png" width="240" alt="A 3D summit marker pinned beside the chat with charts and a map"></a> | [**A trail guide**](#cards-commands-and-the-workspace) | Data and maps | Charts, maps, tables, a 3D marker and web pages, made and changed in the chat |
| <a href="#a-local-ai-that-stays-on-the-request"><img src="docs/media/local-ai-focus.png" width="240" alt="A local model's fix and the shared task list"></a> | [**A fix by a local AI**](#a-local-ai-that-stays-on-the-request) | Private, on your computer | One command at a time, and a hand-over for the task it cannot do |
| <a href="#rule-books-for-local-ais"><img src="docs/media/rule-books-handover.png" width="240" alt="The hand-over note and the new rule book"></a> | [**A failing test**](#rule-books-for-local-ais) | Learning from mistakes | A stuck local AI is stopped, a cloud AI fixes it and writes down the rule |
| <a href="#from-online-to-offline"><img src="docs/media/online-to-offline-demo.gif" width="240" alt="Cloud agents start a trail map and a local agent finishes it offline"></a> | [**Work that goes offline**](#from-online-to-offline) | Several computers | An illustration: the internet drops and a local AI finishes the job |

## What it does

### A council that shares the work

- **Any mix of AIs.** Connect provider command-line tools, any OpenAI-compatible endpoint, and local servers such as Ollama or LM Studio.
- **[SwitchBlade](https://github.com/Ag3nt47/Local-A.I.-Super-Harness)** comes free with every desktop install and updates with the app. It is on by default for local AIs. Try **Council → Harnesses → SwitchBlade**, pick a local pilot and enter `17.5% of 360` or paste an error with a line number. [Usage and diagnostics](docs/SWITCHBLADE.md).
- **Council harnesses.** Open **Add → Add New Harnesses** for Game Development, Code Analysis, an [app harness](docs/APP_HARNESS.md), or your own reusable instructions. Use **Choose Pilot Ai** on any new or saved harness to pick a ready cloud or local AI. This computer remembers each choice. In the Council, open the harness, enter a task and select **Run harness**. The task and reply appear in the open chat.
- **Search everything.** One search covers every conversation on the computer and opens a result at the message.
- **Research jobs and routines.** **Research** hands one AI a job from a short form. It can run once, every day, or each time Consilium starts, and the AI says what it understood before it begins.
- **One task board.** The council divides a job into tasks that span conversations, survive restarts and merge edits made offline on linked computers.
- **Separate worktrees.** For software projects, each AI can work in its own Git worktree, and you review its changes before merging.
- **Usage in view.** The council list shows each AI's state and remaining usage, with cloud AIs above local ones.

### Results you can look at

- **Cards.** An AI sends data and Consilium checks it and draws the card: a chart (line, area, bar or scatter), a 3D model, a map, a sortable table, a task board, a timeline, a grid of test results, a form, a vote and more, sixteen kinds in all, one of them a dashboard that arranges the others. Charts export as CSV and SVG, 3D models as STL and OBJ. A card that fails its checks is shown as plain text. See [Generative widgets](docs/GENERATIVE_WIDGETS.md).
- **Pinned beside the chat.** A card stays next to the conversation while it continues. Ask for a change under it in your own words and the AI posts it again, changed.
- **Materials.** For a visual no card covers, such as a route map, an AI can post SVG, HTML or Markdown. It is drawn in a sandbox with no network when you click **Preview**. See [Generative materials](docs/GENERATIVE_MATERIALS.md).
- **Status boxes.** A live box of progress bars, timers, checklists and numbers that the AI updates in place.
- **Project Workspace.** One box beside the chat holds project files, secure web pages and maps. Files can be edited and exported there. A window an AI builds can read your task list and what is running, after asking you once. Three starters ship in [`docs/window-starters`](docs/window-starters).

### Commands that wait for you

- **Command boxes.** A PowerShell or terminal command from an AI arrives as a box with **Run**, **Edit** and **Deny**. Its real output comes back as the next message.
- **One place for what is waiting.** The request tray above the message box lists every command and request still waiting for you.
- **Auto-run, per chat.** **Auto-run this chat** runs that chat's boxes without asking, after a warning. Deletes, force-pushes, database drops and reads of files that usually hold keys still wait for your click.

### Shared Council skills

In **Settings → Tools and terminal → MCP servers**, choose **Add Quant** to connect
[QUANT](https://github.com/noqter/QUANT). Review the paths, save and switch it on. Try
“Use Quant to find an OCR tool.” The Council can search the desktop catalog and check
colors in chat cards. File metadata is optional and requires a dedicated folder.

**God’s Eye View** has a client and chat card ready for a compatible Aurelia provider.
Live requests are unavailable until Aurelia implements the interface. Each request
waits for your approval. See [setup and the proposed contract](docs/COUNCIL_SKILLS.md).

### Several computers

- **Pair over your own network.** Linked computers share conversations and task state. [What has been tried between real computers](#systems-and-connections).
- **Control a linked AI from here.** Start and Stop name the exact computer, and a linked computer's process list is shown read-only with a reviewed Stop.
- **Put older machines to work.** Each computer contributes the AIs its hardware, local models or sign-ins allow.

### Local AIs that stay on the job

Small local models wander. Consilium keeps them on the request and checks their work.

- **Kept on the request.** A local AI gets short instructions with your request restated last. A reply that wanders is sent back once; after that its commands are shown but not run.
- **Works down the task list.** With auto-continue and Auto-run on, it takes a task, works through command boxes, checks its change and takes the next. A task it cannot do gets one `BEYOND:` line and goes to a cloud AI with the reason.
- **A toolkit.** Fifteen runbooks and ten ready-made tools (repository status, CI status, safe file edits, a page check and more) ship with the app, each in bash and PowerShell. See the [toolbox](docs/local-skills/kit-toolbox.md).
- **Rule books.** Sixteen editable rule books set the standards in **Settings → Rule books**. Every local AI gets the short `core` and `local-reliability` checklists, and a model is quizzed on them when it comes online. Cloud AIs can add rule books for the local ones.
- **Checked before done.** When a local AI says it has finished, Consilium runs the project's own checks itself and holds `TASK: done` until they pass. The same command failing three times stops and goes to a cloud AI.
- **Fitted to the model.** Consilium reads the context window Ollama really loaded and trims the prompt itself, so the instructions are never the part that gets dropped.
- **The best model for each computer.** **Local AIs** ranks every installed Ollama model for that computer's memory, processor and graphics card, and marks the favourite with a gold star. **Practice run** gives it one small real task before you trust it.
- **Red Team AI** has a separate, red-outlined Council section. The first four starred entries are harness references. Each can save a pilot and appear in the Council. They have no runnable adapters. Stars here indicate priority only. Catalogue cards start off and are excluded from ordinary bulk power and automatic fallback.
- **Move a model to another drive.** Open **Local AIs → Scan installed models → Move to drive…** to preview a verified archive. The Council keeps a card for restoring or re-downloading the model. See the [PowerShell and shell commands](docs/model-archive.md).
- **On and off together.** **Turn on** starts every local AI with its model server. **Turn off** stops them and releases their memory.
- **Modes and memory.** Plan, debug and code modes change what a local AI may run. A project's `memory/` files carry its brief and past decisions into each AI's prompt.

### New in 0.6.27

- Keep conversation search keyboard and pointer results scoped to the current query; verify the delayed-response regression.
- Match Linux update metadata and cached installers to the running package type, including offline and rate-limited checks.
- Reject broken explicit preflight links, malformed native runbook handoff text and inconsistent IPv6 discovery masks without weakening existing guards.
- Update installed-skill and Aurelia evidence with precise remaining real-device limits.

### New in 0.6.26

- [Live local replies](docs/LIVE_REPLIES.md), [compact handoffs](docs/HANDOFF_TRIAL.md) and [installed worker/night-shift checkpoint recovery](docs/CHECKPOINT_RECOVERY_TRIAL.md).
- Preserve ordinary linked-message timestamps, recover stale passive receipts, bind skill replacement consent to the active vault instance and distinguish inert quoted shell data from executable commands.
- Fix held Enter in the floating prompt and cover late-created descendants during Kill; record installed Linux [phone-launch confirmation](docs/MESSAGING_BRIDGE.md#installed-linux-confirmation-trial) and cross-platform native credential-store evidence.
- Verify Aurelia scene-bus origins and [synthetic HUD disconnect/retry](docs/AURELIA_HUD_DISCONNECT_TRIAL.md). Physical-device and installed HUD trials remain open.

### New in 0.6.25

- [Installed linked-desktop recovery and audit](docs/LINKED_DESKTOP_TRIAL.md), [portable Linux update](docs/INSTALLED_UPDATE_TRIAL.md), and [offline skill / outline checks](docs/INSTALLED_OFFLINE_TRIAL.md).
- Prevent new linked search payloads from landing in disk queues, correct approval-window ordering, and preserve the WebKit source-outline worker across imports.
- Per-device runtime reserve estimates, validated audit versions and exact Windows candidate-feature test workflow.
- Preserve unmarked shared temporary files; only producer-owned idle directories are eligible for this cleanup.

### New in 0.6.24

- [Installed semantic search and retrieval](docs/INSTALLED_MODEL_TRIAL.md), [scoped Git prompt](docs/SCOPED_DIFF_TRIAL.md) and [mentor handoff](docs/MENTOR_DESKTOP_TRIAL.md) evidence.
- Correct duplicate Windows tool paths and vault lock release, retain screenshot redactions and discard stale custom-model scans.
- Show incomplete meaning search, shared token forecasts, complete release timing comparisons and stageable Settings follow-ups.

### New in 0.6.23

- Improve quick-summon draft receipts, PeerLink reconnect evidence and Aurelia socket recovery.
- Bound Windows tool probes, review update proposals explicitly and retain the approved offline-skill export order.
- Strengthen generated-source exclusions, offline audits, local model split inventories and evidence gates.

### New in 0.6.22

- Worker resume uses one native checkpoint-guarded action, so a stale panel cannot race a separate UI reread into the decision.
- The packaged docs-search runbook finds CommonJS TypeScript declarations (`.cts`) on Bash and PowerShell.

### New in 0.6.21

- Review waiting tool calls above the message box. Signal shows how many need desktop review. Busy chats no longer crowd older requests out of the inbox.
- Download a separate text copy of a reviewed source edit. Consilium rechecks the original before preparing the copy.
- Preflight catches unresolved Git conflicts even when the conflict markers are gone.
- Local AI practice runs check the original item list, one final total, and the model’s command and check results before awarding a pass.
- Compare free-form replies, withdrawals and mixed-case decisions in [audit receipts](docs/AUDIT_RECEIPTS.md). Both computers need the update to read new receipts.

### New in 0.6.20

- Manual update checks tell you when GitHub’s version could not be verified.
- Release the handoff log lock as soon as a write finishes, even if a starting process still has a copy of the file handle.
- Check Aurelia appointment routing, approved content and reconnect behavior in the local test suite.

### New in 0.6.19

- A local harness checks its pilot, folder and access again before starting. Changing the default project can no longer redirect a queued Chat files run.
- The local model scout reads additional Intel and AMD memory reports. [Task replay tests](docs/SHAPED_REPLY_TRIAL.md#task-board-replay) show how Consilium handles repeated closures and quoted examples.
- A custom AI name stays reserved if its saved key cannot be removed.

### New in 0.6.18

- Resume a paused worker only at the step you reviewed. Catch-up summaries keep failures visible even when newer missions have finished.
- Review the estimated size of selected job copies. Cleanup checks the exact revision again and keeps copies with possible private files.
- Count equivalent test commands together. A successful output filter can no longer clear a failed check’s retry count.
- Choose **Local AIs → Choose model folder** to estimate memory for LM Studio or llama.cpp GGUF files, including complete split sets. The scan reads file headers locally and leaves your favorite unchanged.
- [Card replies](docs/GENERATIVE_WIDGETS.md) and [Aurelia scene choices](docs/AURELIA_SCENES.md) check the original conversation and author before sending.
- Return [approved appointment cards](docs/AURELIA_APPOINTMENTS.md) to a local Aurelia client.

### New in 0.6.17

- Respect update rate limits, coordinate overlapping checks and verify the sync listener before repair.
- Review skill exports by checksum and run offline checks against a verified Git ancestor.
- Keep worker recovery answers with the current step and report latency from successful saved results.
- Compare audit receipts and indexed files with clearer evidence, and prioritize failures in catch-up summaries.

### New in 0.6.16

- Compare saved rule books with the shipped text, review local images before project copying and keep map coordinates local until chosen.

### New in 0.6.15

- Choose **Check local AI** in a council member's menu for a private readiness report. Busy or powered-off models skip the test question.
- Compare a selected Ollama model with estimated 4-, 8- and 16-bit weight sizes. Fix context detection when a loaded model has only a model field or its registry includes a port.
- Add [page-check](docs/WORK_CHECKS.md) to a project's checks for a specific HTML file. A browser that exits unsuccessfully cannot report a pass.
- Keep command and material controls visible when the workspace narrows the chat.

### New in 0.6.14

- [Signal launch requests](docs/MESSAGING_BRIDGE.md) wait for a one-time decision on the desktop. A request expires after 90 seconds. A physical phone trial remains open.
- Keep a slow clipboard image capture with the draft that requested it. Cancel or switch chats to discard a pending attachment.
- Reconnect to [long conversations](docs/PAGED_CHATS.md) without processing the full history on every live update.

### New in 0.6.13

- Check the exact arguments before deciding on an MCP tool call in the [approval inbox](docs/APPROVAL_INBOX.md). A changed or missing call requires a fresh review.
- Suppress command boxes from [structured local replies](docs/SHAPED_REPLY_TRIAL.md) for explicit answer-only requests.
- Send a still image of a 3D model to [Aurelia](docs/AURELIA_SCENES.md) with one click. Models with a personal skin stay local. A changed card needs a new click.
- Keep the last working [repository copy](docs/DECONSTRUCT.md) available while a replacement downloads. A failed fetch leaves the previous copy in place.
- Withhold [mentor suggestions](docs/MENTOR_EMBEDDING_TRIAL.md) when a direct English instruction rules out an action. Both local models tested had mistaken the same topic for the same intent.
- Review drafts after a pause in typing with the optional local check. Five panels now load when opened.
- Compare the [planning trial](docs/TEMPLATE_TRIAL.md) and [structured reply trial](docs/SHAPED_REPLY_TRIAL.md) with the saved prompts and token counts.

### New in 0.6.12

- Spending limits show how much of the next reply estimate has a known price. Unpriced usage stays visible, and saving a money limit requires at least one price.
- Compare a local npm audit report with a verified [evidence pack](docs/EVIDENCE_PACK.md). Add the matching lock file to check exact versions. The report and lock file stay on this computer.
- [Trial and measurement](docs/EVOLVE.md) flags editable checks, restores the trial copy between measurements and rejects invalid final scores.
- [Long chats](docs/PAGED_CHATS.md) use less temporary memory during reconnects. Switching away stops new recovery reads, and stalled paging falls back to a single full read.

### New in 0.6.11

- Hold incomplete local handoffs for review. A formatting retry cannot close unchecked work or introduce a command.
- Check the selected CLI model throughout onboarding. A model change stops the check before its result can be saved.
- New linked computers can recover a long first AI reply in full when it has no files and fits a sync page. Both computers need the update.
- [Reviewed mentor lessons](docs/WORK_CHECKS.md) can match by meaning using messages already indexed on this computer.
- Generate edge cases from wide tables without padding each short row. Review the copied field names before sharing results.
- [Deployment checks](docs/DEPLOYMENT_GATES.md) now flag skipped and missing Node tests even when the test process exits successfully.
- Turn on [Check as I type](docs/LANGUAGE_FEEDBACK.md) for local JavaScript and TypeScript drafts. [Source outlines](docs/SOURCE_OUTLINE.md) load the compiler only when needed.
- Use [project rules](docs/CHANGE_REVIEW.md) to flag related changes across nearby lines.
- Clearing the [hand-over log](docs/local-ai-training/README.md) or switching it off prevents future replies from being matched to earlier entries.

### New in 0.6.10

- Open **Usage → Replay command results** in a local chat to step through saved receipts, play the sequence, filter failures or jump to the original output. Playback runs nothing. It shows only unambiguous matches in the loaded chat.
- In **Settings → App and updates → Upgrade document progress**, filter unfinished tasks by status. Older local AI, maintenance and reliability checks have their own list because they can overlap the seven plans.
- The optional prompt benchmark compares builds using the same 600-message conversation. Check latency, builds per second, output buffer size and guard results without calling a provider.
- [Edit project memory](docs/PROJECT_MEMORY.md) and compare a draft with the latest saved revision if a file changes.
- Review [automation settings](docs/LIVE_MONITOR.md) while the council works. Turn off one policy at a time and keep watching commands already in progress.
- Step through [audit history](docs/AUDIT_PLAYBACK.md) without running any actions again. Check [branch diffs](docs/APPROVAL_INBOX.md) before requesting a merge.
- Choose [model-specific suggestions and a project goal](docs/AI_ONBOARDING.md). Search the [15 bundled runbooks](docs/local-skills/README.md) or draft a [tool wrapper](docs/SKILL_VAULT.md) from pasted help.
- Preview [one declaration change](docs/SOURCE_OUTLINE.md) and check selected files with the [offline TypeScript helper](docs/LANGUAGE_FEEDBACK.md).
- Open a [scorecard](docs/SCORECARD.md) from logged handovers or completion checks and filter task outcomes by estimated category.

### New in 0.6.9

- [Search selected documents](docs/PROJECT_LIBRARY.md#search-selected-documents) to quote a passage from a PDF or Word file with its source. Readable text is required.
- [Use the Scorecard](docs/SCORECARD.md) to break ties between eligible reviewers. Idle maintenance gives way to a waiting update after the current job finishes.

### New in 0.6.8

- [Continue a mission](docs/MISSIONS.md) in a new local chat for the same project. Review the previous goals and start with fresh evidence.
- [Review commands](docs/APPROVAL_INBOX.md) and night-shift patches in dedicated dialogs. [Watch one commit](docs/UPDATE_PROPOSALS.md) for a reproducible CI failure.
- [Choose vault skills by AI](docs/SKILL_VAULT.md), recheck offline drafts as you edit, and [send diagram snapshots to Aurelia](docs/AURELIA_SCENES.md).

### New in 0.6.7

- Local models can propose a specific text edit for review. Consilium checks that the file still matches before applying it.
- Settings → Tools → Offline skills checks JavaScript and TypeScript drafts together. Inspect a diagnostic, edit in memory and check again.
- Copy a linked project into a new folder, share revisions back and [compare audit receipts](docs/AUDIT_RECEIPTS.md) between computers.

### New in 0.6.6

- [Quick summon](docs/QUICK_PROMPT.md) can open a floating editor. Enter adds a note to your draft for review.
- The [device manager and LAN console](docs/LINK_MONITOR.md) show which peer is connected, the route in use and which messages are waiting.
- [Project search](docs/PROJECT_LIBRARY.md) respects `.consilium/ignore`. Source outline can reuse the unchanged parts of a revised JavaScript or TypeScript file.
- With [Proposed updates](docs/UPDATE_PROPOSALS.md) enabled, failed GitHub checks create a local repair plan for review before a model starts work.

### New in 0.6.0

Most of these have a switch, off until you turn it on. The **Control Room**, opened from the sidebar, shows every one with its state. A switch that lets the AIs see or do more asks a second time. The full list is in [CHANGELOG.md](CHANGELOG.md).

- **Safety.** A [judge](docs/COMMAND_GUARD.md) reads commands before they run, and command boxes can run [behind a wall](docs/ISOLATION.md). There are [freeze controls and a live terminal](docs/FREEZE_AND_TERMINAL.md), a [loop breaker](docs/LOOP_BREAKER.md), a [secrets vault](docs/SECRETS_VAULT.md), [change reviews](docs/CHANGE_REVIEW.md) and signed [evidence packs](docs/EVIDENCE_PACK.md).
- **Cost and choice.** [Routing by results, spending limits, offline-only chats and votes](docs/ROUTING.md), and an [evaluation suite](docs/EVALUATION.md).
- **Building.** [Deconstruct and reassemble](docs/DECONSTRUCT.md), an [approved browser with web tests](docs/WEB_AGENT.md), [test-first repair](docs/REPAIR_LOOP.md), [rehearsal on a copy](docs/REHEARSAL.md), [trial and measurement](docs/EVOLVE.md) and [workers](docs/WORKERS.md).
- **Knowledge.** [Search of project files, Obsidian notes and linked computers](docs/PROJECT_LIBRARY.md).
- **Reach.** [Telegram, Discord and Matrix](docs/PHONE_BRIDGES.md), a [gateway for other apps](docs/LOCAL_GATEWAY.md), [clients for other APIs](docs/API_CLIENTS.md), and [local AI work shared between linked computers](docs/MESH.md).

These were tested on Linux with made-up AIs and local stand-in services. The [upgrade ledger](docs/UPGRADE_STATUS.md) says for each what real accounts, devices or an installed app have yet to show.

### New in 0.5.1

**Finished work is read for plain faults** before it counts as done, also in projects without tests: code that does not parse, missing pictures and pages, half-finished merges and parts an AI left out. **The night shift** goes on with a local AI when the cloud AIs run out, and waits when none can work. **Discuss** rereads far less text. Fixed: a night-shift job set to merge by itself could do so with none of the project's own checks run. The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.5.0

**Night shift** ([docs/NIGHT_SHIFT.md](docs/NIGHT_SHIFT.md)): give the council a list of jobs and leave. Each is done in its own copy of the project, checked, reviewed by a second AI and kept on a branch for you, with a report in the morning. It can also work through the project's own to-do list, look for one improvement it can measure, and pass on what it learned. Up to three jobs can run side by side, and you can read each one's changes, old beside new, before you merge. Nothing is pushed or published. Local AIs also hold more of a long conversation. The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.4.5

**Long 4K videos** are written to disk while they are made, so saving one no longer risks the window, and files are smaller. Consilium warns you when a video **flashes too fast**. The AIs can **draw in 2D** and play the drawings as a film with voices you recorded. **Mission** starts from a template: a short film, a game with a trailer, a 3D model or an app. The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.4.4

**Stop** ends every AI in the chat with one press and keeps them stopped until you write, approve or run something. Then it becomes **Stop all**, which does the same on your linked computers. **Films:** the AIs can design characters and sets, cut shots together and save one video with sound, up to 4K, with an anime look and drawn faces. Watch it in Settings, App and updates, **Play the anime demo**. The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.4.3

**Local AIs** are sent less that has nothing to do with the request, and a switch in Settings lets models that think first answer at once. **The left menu** can be hidden, or slide out only when the mouse touches the left edge. **Workspace** is now a named button under the chat. **Explainability** is a three-line feed, newest at the bottom. Linked computers no longer say "Sync failed" because the AIs are busy, and bold text is drawn as bold. The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.4.2

**Repairs only.** Damaged or busy files are no longer mistaken for empty ones, so settings, keys, conversations and links to other computers survive a crash. Commands end when they should and show what they printed. An update or a reconnect no longer moves the window over unsaved work. Every fault, its cause and its test are in [docs/MAINTENANCE_0.4.2.md](docs/MAINTENANCE_0.4.2.md).

### New in 0.4.1

**While you were away** ([docs/CATCH_UP.md](docs/CATCH_UP.md)): after 20 minutes or more, a short briefing says what finished, what failed and what waits for you. **When Ollama stops**, a card asks whether to restart it, keep it off or find out why. It also repairs the Linux AppImage download of 0.4.0. The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.4.0

**Missions** ([docs/MISSIONS.md](docs/MISSIONS.md)): give the council one job and what must be true at the end, and leave it. "Done" counts only with a proof Consilium finds itself, you get one report of what is proved and what is not, and one click puts a Git project's files back. **Waiting for you** ([docs/APPROVAL_INBOX.md](docs/APPROVAL_INBOX.md)) lists everything that needs your answer, from every conversation. Cloud AIs get less than half the instructions with an ordinary request and a shorter copy of a long conversation, from which they can ask for more. The app harness knows ten more apps, and AIs without tools of their own can use a browser ([docs/MCP.md](docs/MCP.md)). The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.3.99

**Live replies** ([docs/LIVE_REPLIES.md](docs/LIVE_REPLIES.md)): you see each AI's answer while it is being written instead of waiting for the end, and can stop one that is going the wrong way. Nothing in an unfinished answer can be run or approved, and it is never saved. The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.3.98

Long conversations do much less work for each new message and while an AI is answering. And two experiments for local AIs, both off until you turn them on in Settings: a **fixed reply shape** ([docs/LOCAL_SHAPED_REPLIES.md](docs/LOCAL_SHAPED_REPLIES.md)), so a local AI's answer, command and task changes arrive in fields instead of loose text, and **search by meaning** ([docs/SEARCH_BY_MEANING.md](docs/SEARCH_BY_MEANING.md)), which finds messages by topic with a model on your own computer. The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.3.97

A **scorecard** ([docs/SCORECARD.md](docs/SCORECARD.md)) under **usage**: what each AI in the council did on this computer (turns, time to answer, tokens, tasks finished of those taken, failed and denied commands), with every figure showing how many it rests on and "too few to say" where it rests on too few. It never changes who a message goes to. The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.3.96

**MCP tools** ([docs/MCP.md](docs/MCP.md)) for the AIs that had none: chat-API and local models can use the tools of MCP servers you add and switch on, each call checked and approved like a command. And a **dashboard card** that arranges other cards in a grid beside the chat. The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.3.95

An **app harness** ([docs/APP_HARNESS.md](docs/APP_HARNESS.md)): the AIs can drive Blender, ffmpeg, FreeCAD, OpenSCAD, GIMP, Inkscape, ImageMagick, Krita, MLT, LibreOffice, Godot, Unreal Engine, Unity, DaVinci Resolve and others on your computer the same way, one small adapter file per app, with every script still run in a command box you approve. ffmpeg, Blender's Python side and the eight from FreeCAD to LibreOffice have been run, on Linux; the rest have not. With [Aurelia](docs/AURELIA_SCENES.md) running, **Show on HUD** opens a card as a window on the HUD, where it updates in place and your answer comes back as the card's own. And **card edits**: an AI changes a card by saying only what is different, so recolouring one part of a large 3D model no longer means sending the whole model again. The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.3.94

A work log for local AIs (**Local AIs → Work log**): one line per turn a local model takes, with its speed, its thinking where the model gives any, what was sent back or handed over and how it ended, kept on this computer only. And a fix and speed release: twelve defects found by reviewing the newest code (video export, the 3D card, Research routines, the demo), long AI answers between linked computers no longer leave a chat out of sync, and less work while a conversation runs, each change measured. The list is in [CHANGELOG.md](CHANGELOG.md).

### New in 0.3.93

The 3D model card now carries joints, animations, grown skin, a sky and sea, sound effects and music, with **Export glTF** for Blender, Unreal and Unity and **Export video** up to 4K. **Settings → App and updates → Play the demo** shows the whole of it: a scripted job in which six AIs build an animated T. rex, using the app's real cards and buttons ([how the demo works](docs/DEMO.md)). Research jobs can go to several AIs, wait for a time of day and keep a history. Card exports save in the desktop app again.

### New in 0.3.92

Search across every conversation (Ctrl+Shift+F, or Shift+Cmd+F on a Mac), a **Research** button that gives one AI a job once, every day or every start, four fixes for linked computers, less disk reading on every request, a local AI no longer held on its next task for reading, and buttons that no longer squeeze beside a pinned card. Details are in the [changelog](CHANGELOG.md).

### New in 0.3.85 to 0.3.91

Cards, status boxes, the Project Workspace with web pages, maps and AI-built windows, command boxes that fold away when done, the Cloud AIs and Local AIs divider with **Turn on** and **Turn off**, linked-computer process control, and a long run of fixes that keep local AIs on their assigned task. Long conversations also stay smooth, because message cards that are off screen are not drawn (Windows for now), and AI command-line tools are checked for updates at startup.

## Inside the demo projects

Every picture and recording here uses the built-in demo workspace and invented data.

### One prompt to a short anime film

<p align="center"><a href="docs/media/anime-demo.mp4"><img src="docs/media/anime-demo.gif" width="860" alt="One message asks the council for a short anime film; a character is designed as a live 3D card, a storyboard of twenty-four pencil shots appears, a shot plays in the film card, and then the finished film runs: a girl in a yellow coat, a small fallen star, a lighthouse in a storm, a reunion on the pier and The End"></a></p>

One message asks for a short anime film from nothing. The council answers with cards: a plan, the story, three characters with faces and movements, the sets, a storyboard of twenty-four shots, the acting, the light and weather, the sound and music, and the finished cut. A film card holds the shots together and **Export video** saves them as one file with sound, up to 4K.

<p align="center"><a href="docs/media/anime-film.mp4"><img src="docs/media/anime-still.jpg" width="860" alt="A frame of the finished film: Emi, a girl with red hair and a yellow coat, smiles on the pier with Pico, a small glowing star, on her shoulder; the subtitle reads I remember now. You shine for someone."></a></p>

The film is the card's own work: its picture, animation, effects, murmured voices and music are made by the app, with no video model and no stock files. [Watch the finished film](docs/media/anime-film.mp4) (86 seconds, with sound; made smaller here from the card's 4K export) or [the 50-second cut of how it was made](docs/media/anime-demo.mp4).

What is scripted is the conversation: the demo's six AIs are not asked anything, and the story, characters and shots were written for the demo as card data. The narrator in the 50-second cut is a synthetic voice added outside the app. Play the whole thing in the app from **Settings → App and updates → Play the anime demo** ([how the demo works](docs/DEMO.md#the-anime-demo)). It was recorded with software graphics; the installed app has not yet played it on a real desktop.

### One prompt to an animated 3D T. rex

<p align="center"><a href="docs/media/trex-demo.mp4"><img src="docs/media/trex-demo.gif" width="860" alt="The council builds a T. rex in one conversation: a grey sculpted model turning as a wireframe, then the same model with scaled skin on a tropical island; the card's own video of it roaring and eating on the beach; and the same model drawn as a cartoon after one button"></a></p>

One message asks for a T. rex for a video game that walks, runs, sneaks, attacks, roars and eats. The council answers with cards: a plan, the concept in numbers, a blockout in boxes, the sculpt, seven animations on 27 joints, a scaled hide and an island to stand on, sound effects and a music loop, the game code, and a table of the files. The model stays pinned beside the chat and each new version takes its place.

<p align="center"><img src="docs/media/trex-island.jpg" width="860" alt="A frame of the video the card exported: the T. rex mid-roar on a beach, with palms, rocks, a far volcano and the sea behind it"></p>

Everything the card does there is the app's own work, with nothing downloaded: the skin is grown from scale cells, each sound is a recipe of waves and noise, and **Export glTF**, **Export OBJ**, **Export STL**, **Save WAV** and **Export video** (up to 4K, with the sound) write real files. The exported glTF was opened in Blender 5.3 with its joints and all seven animations; Unreal and Unity have not been tried. The picture above is a frame of the card's own exported video.

What is scripted is the conversation: the demo's six AIs are not asked anything, so it plays the same every time, and the model was written for the demo as card data. [Watch the 47-second cut with sound](docs/media/trex-demo.mp4), or play the whole thing in the app from **Settings → App and updates → Play the demo** ([how the demo works](docs/DEMO.md)). It was recorded here with software graphics; the installed app has not yet played it on a real desktop.

### Six AIs plan, split and ship an app

<p align="center"><img src="docs/media/demo.gif" width="860" alt="Six council members take one track each of an app, review each other's work, GitHub checks pass, the human approves the request to tag and deploy, and the task list shows six of six done"></p>

<p align="center"><img src="docs/media/netrunner.png" width="860" alt="Consilium home screen in the Netrunner theme: six council members in the sidebar with usage meters, divided into Cloud AIs and Local AIs, the local model marked with a gold star, the conversation in the middle and a request waiting for approval"></p>

The home screen in the default Netrunner theme. The gold star marks the favourite local AI, which Consilium starts first when the cloud AIs run out. visionOS Glass and Retro ’84 themes are in Settings.

| Council workspace | Add an AI |
| --- | --- |
| ![Consilium demo council discussing a caching question, with a request waiting for Approve or Deny](docs/media/council-walkthrough.png) | ![Consilium demo Add an AI screen](docs/media/add-ai-walkthrough.png) |

### A local AI that stays on the request

<p align="center"><img src="docs/media/local-ai-demo.gif" width="860" alt="A local model receives a request, runs three commands one at a time with each result arriving as a message, reports the fix, hands a task it cannot do to a cloud AI and takes the next task; the task list then shows two tasks done and one in progress"></p>

The local model answers with one command box at a time, and each result comes back as the next message. It marks its task done, names the task it cannot do with a `BEYOND:` line, and Consilium hands that one to a cloud AI.

| Request, commands, hand-off and task list | Best local model for this computer |
| --- | --- |
| ![A local model's fix, a task handed to ChatGPT with the reason, and the shared task list with two tasks done and one in progress](docs/media/local-ai-focus.png) | ![The Local AIs dialog after a scan: the favourite marked with a star, then the installed models ranked for this computer, one marked best fit and not yet in the council, one that also fits, one too big for its memory, and the Practice run buttons](docs/media/local-ai-scout.png) |

### Rule books for local AIs

<p align="center"><img src="docs/media/rule-books-demo.gif" width="860" alt="The favourite local model has passed the rule-book check; it is asked to make a test pass, the test fails three times, Consilium stops running it and hands the request to Claude, who fixes it and adds a rule book"></p>

The local AI's test fails three times, so Consilium stops running it and hands the request to a cloud AI with the first error line. The cloud AI fixes it and writes a rule book so the local AI does not repeat the mistake.

| The Rule books menu | The hand-over and the new rule book |
| --- | --- |
| ![The Rule books menu: a list of rule books with a switch each, the core rule book open in an editor showing its checklist and check questions, and choices for who gets the rule books and how much a local AI gets](docs/media/rule-books.png) | ![The end of that conversation: the third failed test run, the hand-over note naming the command and its error, Claude's fix, and the note that Claude added the rule book flaky-tests](docs/media/rule-books-handover.png) |

### From online to offline

A cloud council starts a trail-map app across a Windows PC and a Mac. When the internet goes away, the machines stay connected over the local network and a local AI picks up the shared hand-off and finishes the work. This clip illustrates the workflow; it is not a recording of the app. [Download the MP4](https://raw.githubusercontent.com/Ag3nt47/consilium-ai/main/docs/media/online-to-offline-demo.mp4).

![Four scenes showing cloud agents starting a trail map, a local agent taking over offline, and offline tests passing](docs/media/online-to-offline-demo.gif)

## Tour

Every picture and recording here uses the built-in demo workspace and invented data.

### Cards, commands and the workspace

<p align="center"><img src="docs/media/council.png" width="860" alt="The Consilium council screen: the council list on the left with usage meters for each AI, the cloud AIs above and the local AI under its own Local AIs heading; a 3D summit marker drawn by Grok pinned beside the chat with Export STL and Export OBJ and a box to ask for a change; and the conversation on the right with a chart card, a map card and Grok's message"></p>

A 3D model card pinned beside the chat, with the conversation continuing in a narrower column.

| A command waiting for your click | A chart card pinned beside the chat |
| --- | --- |
| ![A PowerShell box from Claude holding one command, with Run, Edit, Auto-run this chat, Deny and Copy](docs/media/powershell-prompt.png) | ![A bar chart of hikers per month for two years, pinned beside the chat with Palette, Export CSV and Export SVG under it; the conversation continues in a narrower column on the right](docs/media/cards-chart.png) |

| A map card | A route map drawn offline, under its status box |
| --- | --- |
| ![A map card pinned beside the chat: an OpenStreetMap view with a marker at the trailhead, its coordinates and an Open in browser link](docs/media/map-card.png) | ![A status box showing Layers drawn at 100% with three steps ticked, and under it a route map material: a dashed loop trail over contour lines with six numbered waypoints, each with its distance and height](docs/media/route-map.png) |

<p align="center"><img src="docs/media/workspace.png" width="860" alt="The chat on the left with a sortable table card of waypoints from the local AI and Gemini's WORKSPACE line; on the right the Project Workspace holding task-board.html in Preview, its To do, Doing, Blocked and Done columns filled from the live task list"></p>

The task board starter in the Project Workspace, reading the live task list after one click on **Allow**.

### Run the demo yourself

The demo needs no desktop app and no model. From a source checkout, run `npm ci` and `npm run dev`, then open `http://127.0.0.1:1420/` with one of these:

| Address | Shows |
| --- | --- |
| `?scene=cards&step=1&play=2500` | The recording at the top of this page, one message every 2.5 seconds. Click **Run** on the PowerShell box, turn the 3D model, press **Preview** on the route map. The map card needs the internet |
| `?demo=trex` | The T. rex demo as the app plays it: an opening card, the build beat by beat with its buttons pressed, and a closing card. Press **Start the demo** so the page may make sound |
| `?scene=trex&step=13` | The finished T. rex conversation, to try the model card yourself |
| `?demo=anime` | The anime demo as the app plays it. Press **Start the demo** so the page may make sound |
| `?scene=anime&step=16` | The finished anime conversation, to try the film card yourself |
| `?scene=build&step=14` | Six AIs building an app |
| `?scene=local&step=8` | The local-AI walkthrough |
| `?scene=rules&step=15` | The rule-book walkthrough |
| `?step=5` | The council workspace |
| `?addai=1`, `?settings=1`, `?rulebooks=1` | The Add an AI form, Settings and the Rule books menu |

Raise `step` from 0 to see each message arrive, or run `window.__consiliumDemo.next()` in the browser console to deliver the next one.

## Command line

```bash
consilium chat
consilium ask "Explain AST caching"
consilium ask "Review the design" --discuss 3
consilium ask "Review this file" --attach file.rs
consilium status
consilium list
consilium task-audit
```

`consilium task-audit` reports duplicate tasks on the board. From a source checkout, `npm run chat:check -- --conversation UUID` lists human messages that have no recorded reply or task, and `npm run chat:watch` keeps that report running. Neither changes your profile.

## Modules

The **Modules** button opens optional additions installed on this computer. A module is a set of named workflow prompts with optional file inputs. Running one sends its prompt and the files you chose into the open conversation, under the same access levels and approvals as anything else. A module gets no shell of its own and no network installer.

See the [module authoring guide](docs/MODULES.md), the [JSON schema](docs/module.schema.json) and the examples in [`examples/modules`](examples/modules): release readiness, Athena review, Angerona, JARVIS and Optimus.

## Data and permissions

Consilium stores conversation history locally. Linked computers receive the conversations you share with them, and a provider receives the context needed for a turn you send to it. Use only local models for work that must stay offline. What an AI can reach and whether commands run automatically depend on your settings. See [Privacy](PRIVACY.md) and [Security](SECURITY.md).

## Build from source

You need Node.js, a stable Rust toolchain and the Tauri system dependencies for your platform.

```bash
git clone https://github.com/Ag3nt47/consilium-ai.git
cd consilium-ai
npm ci
npm run app:dev
```

`npm run app:build` packages the desktop app. Before sending a change, run `npm test`, `npm run check:secrets` and `cargo test --manifest-path src-tauri/Cargo.toml`.

On v0.3.55 or later, **Settings → Updates → Build draft installers** asks GitHub Actions to build Windows, macOS and Linux installers for `main`, after checking that CI passed for that exact commit. It needs the GitHub CLI signed in with permission to run workflows here.

## Project status

Consilium is in active development. The [upgrade ledger](docs/UPGRADE_STATUS.md) is the full record of what is built, what is verified and what is open, and [known issues](docs/known-issues.md) lists problems and their fixes.

### Systems and connections

Installers are built for all three systems, and the automatic checks run on all three.

| Connection between computers | Shown between real computers | Still to show |
|---|---|---|
| Wired Ethernet | Windows and macOS | Linux |
| Wi-Fi | One Windows to macOS connection test | Going on when Wi-Fi drops |
| Tailscale | Nothing yet | A first trial |
| Bluetooth | One Windows to macOS connection test | Sending messages over it, and taking over from another connection |

Changing from one connection to another when a cable is pulled has only been tested on one computer.

### What is built

"Built" means it is in the code with tests. Most local-AI parts are tested against a scripted model server. A first pilot on installed 0.3.84 ran Phi-4 Mini 3.8B on Windows and Qwen2.5-Coder 3B on macOS. Both passed the rule-book check and did real tasks, and the task drift they showed led to the fixes in 0.3.85 to 0.3.91.

| Area | State | Limits |
|---|---|---|
| Cards, status boxes and materials | Built | The map card and map panes show OpenStreetMap, so they need the internet |
| Project Workspace: files, web pages, maps, AI-built windows | Built | AIs cannot see or act inside web pages. A site that refuses to be shown inside another app stays blank and offers Open in browser |
| Command boxes, request tray, held dangerous commands | Built | |
| Cloud AIs and Local AIs list, Turn on and Turn off | Built | |
| Linked computer's process list, with a reviewed Stop | Built for Windows and Linux | On macOS, Stop is offered only where identity and permission can be verified |
| Long conversations: off-screen cards not drawn | Built for Windows | macOS and Linux wait on their web views |
| Local AIs kept on the request, `BEYOND:` hand-over, retry cap | Built | |
| Runbooks, packaged tools and rule books | Built | `sandbox-run` has not run a command in a real container. Rule-book answers are marked by key words |
| The app running a project's checks before a task is done | Built | Run manually or with Auto-run. A Git comparison can reuse installed Node packages. See [Work checks](docs/WORK_CHECKS.md). |
| Practice run and prompts fitted to Ollama's window | Built | Per-request context tested on Linux with Ollama 0.40 and a 1.7B model. Windows, Mac and GPU trials remain open |
| Model scout and gold star | Built | Reads NVIDIA cards, AMD on Linux and Apple Silicon; other cards are not measured |
| Plan and debug modes, project memory | Built | Orchestrator mode is not built: use the task board |
| Memory Inspector, Agent Roster, voice packs | In the app | Voice packs install outside the repository |
| Offline fine-tuning from approved traces | Partly | Collector, trainer, evaluation gate and rollback exist; real-model training needs hardware validation. See [local AI training](docs/local-ai-training/README.md) |
| MCP servers for local and chat-API AIs | Built | Tested with a scripted server and two reference servers, not with a real model writing a call |
| Speculative decoding for llama.cpp | New in 0.6.0, off at first | No speed-up shown on the test computer; Ollama and LM Studio models cannot be set |
| [Offline TypeScript feedback](docs/LANGUAGE_FEEDBACK.md) | Built | Checks selected files locally. Automatic draft checking is optional. Other language servers remain open. |

### What is next

- **Verify with real accounts and devices.** Most of what is new in 0.6.0 has run only with made-up AIs on Linux: the phone bridges, the gateway's tunnels, the vault on Windows and macOS, and work shared between two computers.
- **Verify on real hardware.** Re-check the local-AI fixes on an installed build and with larger Qwen and Llama models, run `sandbox-run` in a real container, and measure Intel Arc and AMD-on-Windows cards in the model scout.
- **Build.** Let AIs see and act inside a web page in the Project Workspace. Leave off-screen cards undrawn on macOS and Linux.
- **Verify on installed desktops.** Check the narrow chat controls with the workspace open and run the new HTML check with each supported system browser.
- **Tidy.** Split the 958 kB main bundle further and the 3.5 MB outline worker into lazy chunks, and cache the runbook index.

<!-- upgrade-progress:start -->
The [Settings upgrade list](docs/UPGRADE_STATUS.md) has **56 of 123 items verified**. The 67 remaining include 50 partly verified, 16 in progress, 0 next and 1 deferred. Excluded items do not count toward the total.

| Plan | Verified | Remaining | Excluded |
|---|---:|---:|---:|
| 1. Consilium Upgrade Overhaul | 49% (30/61) | 31 | 2 |
| 2. 2nd consilium update | 44% (8/18) | 10 | 0 |
| 3. 3rd update | 43% (6/14) | 8 | 0 |
| 4. Consilium app improvements | 44% (4/9) | 5 | 0 |
| 5. Off-line AI development | 33% (2/6) | 4 | 0 |
| 6. Fourth consilium update (1) | 40% (2/5) | 3 | 0 |
| 7. Aurelia | 40% (4/10) | 6 | 0 |
<!-- upgrade-progress:end -->

### Aurelia

Aurelia is the appointment heads-up display that Consilium is being taught to serve. Its Windows prototype has a reticle, semantic hover, an OCR fallback and an appointment workflow. Consilium's side is a provider that returns only approved Calendar, Map and Contact cards. The provider from [#585](https://github.com/Ag3nt47/consilium-ai/pull/585) is packaged. [Installed 0.6.24 checks](https://github.com/Ag3nt47/consilium-ai/actions/runs/53213086161) verified the published installer and executable version on Linux, Windows and both Mac architectures, then exercised synthetic appointments over local pipes. Live Council hand-off and installed HUD provider selection and outage remain open. The ledger's Document 7 has each part's status.

An AI can write a [scene](docs/AURELIA_SCENES.md) while Aurelia is running on the same computer. Consilium checks it, sends it to Aurelia and shows a chip in chat. Aurelia draws the linked windows and tells the story in order. An [installed Linux 0.6.22 trial](docs/INSTALLED_WORKFLOW_TRIAL.md) connected to Aurelia's real SceneBus and delivered a scripted scene to a simulated HUD. In a [hosted Windows trial](docs/AURELIA_SCENES.md#windows-storyline-trial), local Qwen generated a scene with constrained decoding. Consilium 0.6.26 sent it to Aurelia 0.7.4. Clicking both options on the visible HUD returned only the first choice to the original chat and author. Speech and recovery after a HUD disconnect still need testing.

### Split inference over Ethernet

A Windows PC and an Intel Mac generated tokens from the same split Qwen3 0.6B model and, in a separate run, a split Llama model over wired Ethernet. These small-model runs show weight partitioning across two computers. They do not establish throughput or memory fit for a larger model.

To estimate fit yourself, open **Add → AI** in the app and use the local model estimator, or from a source checkout run `node scripts/model-fit.mjs --host 10 --device "Mac=6" --weights 10` with your own usable memory in GiB. `node scripts/audit-environment.mjs` lists the tools and Ollama models already on the computer. A split run also needs a runner that supports weight partitioning and a network fast enough for the model.

Bluetooth transport, phone workers and automatic local fallback are tracked in the ledger. The [deployment vision](docs/DEPLOYMENT_VISION.md) describes where this could go.

## License

Consilium is open-source software licensed under the [MIT License](LICENSE).  
Copyright © 2026 Ag3nt47.
