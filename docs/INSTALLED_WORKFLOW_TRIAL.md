# Installed Linux checks for approvals, the terminal, briefings and Aurelia

Codex used the [installed Linux 0.6.22 package](INSTALLED_MODEL_TRIAL.md) on Debian 13
x86-64. The executable SHA-256 matched that report. Each run had its own disposable
profile, project, home directory and authenticated Xvfb display. Keyboard and pointer
input drove the 1240 × 820 Tauri window. Local HTTP fixtures supplied council messages
or errors. No personal accounts, projects or linked computers took part.

## Waiting for you and the live terminal

Two conversations shared a read-only local member named Pilot. Automatic command
approval was off and terminal watching was on. The first chat, **Willow observations**,
received a Bash command box. The second, **Amber approvals**, received a different one.

1. **Waiting for you** showed two items in two conversations, Willow first. In Amber,
   **Review command** showed `echo amber-dismiss`. **Deny** left a denial referencing
   command zero of the original message. It left no start marker. The count fell to one
   item in one conversation.
2. **Show in chat** went from Amber to the source message in Willow. With **Live terminal**
   open, **Review command** showed the following three lines in one box.

   ```bash
   echo willow-start
   sleep 120
   echo willow-end
   ```

3. **Run once** started the command. At 5 and 19 seconds the drawer showed Pilot, the
   elapsed time, **Interrupt** and the first output line only. The command text itself
   included both echo statements. At **Ended**, both output lines were visible.
4. The chat receipt named the same message and command index, exit code 0 and 120.0 s.
   The profile contained one start marker, for Willow only. Automatic approval remained
   off. A later 24-hour briefing reported one command run and none left failing.

This checks command boxes. Provider-specific [output limits](FREEZE_AND_TERMINAL.md)
still apply. The trial did not cover window control, phone approvals or MCP calls.

## A real absence with the window in front

In another profile the local fixture returned HTTP 500 on a chat request and its
retry. Consilium saved one answer error in **Main window**. The window remained in
front without input. The clock and saved presence record were untouched. From the
send action to the return pointer movement, 20 minutes and 22 seconds elapsed.

There was no briefing or offer just before that movement. Moving the pointer
revealed **While you were away** in the sidebar without opening a dialog. Clicking it
showed “1 answer ended in an error. You were away for 20 minutes.” Only **Main window**
appeared. **Show in chat** cleared the offer and returned to the chat with its error.
The fixture logged three chat completion requests in total, one at startup and two
for the failed turn. The briefing added none. The app’s regular four-minute
[keep-warm checks](../src-tauri/src/ollama.rs) continued during the absence.

## The installed app and Aurelia’s scene bus

The [Aurelia source](https://github.com/Ag3nt47/Aurelia-HUD---Augmentation-Engine/tree/286a3a821f503806a8dee16a357f9079b986be06)
ran with Python 3.12.16, websockets 16.0 and Pydantic 2.13.4. The five imported modules
for the bus, paths, schema, widget calls and privacy matched that revision. A Python
`open_peer("hud", …)` client stood in for the HUD. The bus and Consilium’s installed
WebKitGTK client used their ordinary discovery and authentication paths.

- **Reconnect.** With Consilium already running, we started `SceneBus()` at
  `ws://127.0.0.1:8765` in the same private data directory. One provider named
  `consilium` joined from `tauri://localhost` after 1.14 seconds. Stopping the bus
  removed its discovery file. A new bus published a different token with no group
  or other access to the file. The same app joined it in 3.54 seconds. These single
  observations include startup and polling every 50 ms.
- **Scene.** After reconnecting, Pilot supplied a scripted scene titled *Willow plan*
  with one `action_deck` window. The HUD peer received the conversation-scoped story and returned
  action `short` from window `choices`. The chip showed **you chose Summarize**.
  One `SCENE-ACTION:` in Willow named Pilot and the original event. Pilot’s response
  referenced that choice.
- **Briefing.** **Catch Me Up → Brief me on the HUD** delivered a timeline of both
  chats, with a headline and two narration cues pointing at the corresponding events.
  This also exposed incorrect wording for a manual report, described below.
- **Card.** **Show on HUD** sent poll `willowpoll` version 1 in a single window. After
  switching to Amber, the HUD peer voted for `silver` on that Willow poll. Amber stayed
  open. Willow received one `WIDGET-ACTION:` addressed to Pilot and the poll’s original
  event, followed by the matching response. Repeating the vote left the same one
  action in Willow and zero in Amber.

The test established message delivery. Rendering, speech, a live model writing scenes,
linked authors and installed Windows or macOS desktops still need separate checks.
The installed version predates the newer socket recovery changes.

## Regressions found in 0.6.22 and checked in source

- The terminal drawer covered the **Close** button of **Waiting for you** in the
  installed window. In Chromium, open `?terminal=1` and use the command palette for
  **Waiting for You** and **Catch Me Up** in turn. At 1240 × 820 (Netrunner),
  760 × 820 (GlassOS) and 440 × 820 (Retro '84), the center of **Close** missed the button
  in all six cases. Loading the updated `approval-inbox.css` and `catch-up.css` over
  the same demo put both dialogs above the drawer. All six clicks then closed only
  the chosen dialog and left the drawer open.
- Opening **The last 24 hours** manually told Aurelia the user had been away for
  24 hours. The panel now passes the type of report to `catchUpScene`. Two reports
  generated from the same 24-hour data passed through the real bus. The manual one
  announced the last 24 hours. Only the absence report announced time away.

The source checks are separate from the installed package observations. Run
`node --test tests/approval-inbox.test.mjs tests/catch-up.test.mjs tests/scene.test.mjs`
for the layer, briefing and scene regressions. To check the scene round trip with
Aurelia’s actual bus, set `AURELIA_REPO` and `AURELIA_PYTHON` and run
`node --test --test-name-pattern='a scene from Consilium reaches' tests/aurelia-live.test.mjs`.

## Live replies remain unverified

In a separate profile with live replies enabled, two requests reached the real
[Qwen2.5-Coder 0.5B model](HANDOFF_TRIAL.md) through the
[desktop trial server](../scripts/desktop-model-trial.mjs). Both requested streaming,
with 1,712 and 1,543 input tokens. Both server processes ended before logging the
first text chunk. Consilium reported a connection error. A successful run must still
show a partial answer before completion and check that only the final reply persists.

## Windows MCP inbox trial

The [hosted Windows workflow](../.github/workflows/windows-mcp-approvals.yml)
installs the published 0.6.25 package after checking its SHA-256. It runs in
a disposable GitHub-hosted session when the trial files change on a pull
request from this repository. It can also be run manually on main.

The fixture gives the app a fresh profile with no Council members and two
synthetic chat journals. The saved MCP switch matches only the local test
server and its exact arguments. The installed client starts that server over
stdio, lists its tools and checks the requests. The driver opens **Waiting for
you** through Windows UI Automation. It checks the title, server, tool and
arguments in each review before denying Amber and choosing **Run once** for
Willow. Neither choice may enable automatic approvals.

A passing run requires an empty inbox, a normal exit, no tool call before
**Run once**, one server call in total, exactly one start record and the two
matching decisions in their source conversations. The result must contain the
approved echo and refer to the original box. The job prints hashes and
synthetic observations and uploads no profiles.

This covers the installed client with a previously enabled test server.
It leaves server enrollment, live model requests, window control, macOS and
the newer 0.6.26 JSON-RPC changes for separate checks.
