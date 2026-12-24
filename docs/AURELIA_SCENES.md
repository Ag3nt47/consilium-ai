# Aurelia scenes

A **scene** is how an AI in Consilium puts a multi-part answer on the Aurelia HUD: a few
linked windows beside what you are looking at, lines between the elements that match, and the
story told one beat at a time.

Aurelia owns the whole capability: the contract, the bus the messages travel on, the windows,
the leader lines, the themes and the briefing. Consilium is the brains that decides what the
story is. Its side is deliberately thin, so the two apps never grow two versions of one
feature:

| Consilium does | Consilium does not |
|---|---|
| Tell the AIs how to write a scene, only while Aurelia is running | Draw a scene window, a leader line or a briefing |
| Check a `scene` block against Aurelia's own schema | Keep its own copy of the rules (the schema is copied from Aurelia unchanged) |
| Hand the scene to Aurelia's bus on this computer | Host a bus, or reach any other computer |
| Show a chip in the chat: where the scene went, and what it holds as text | Turn a scene into a widget card. Widgets (`docs/GENERATIVE_WIDGETS.md`) stay a separate thing in the chat |
| Pass the pointer both ways, and report a choice made on the HUD to the AI that drew the scene | Approve or run anything because of a click |

![The chat chip for a scene that Aurelia is showing. Its status reads "Shown in Aurelia · you chose Propose rollback", the windows are listed by title, and under it the choice appears as a line in the chat.](images/aurelia-scene-chip.png)

![The Aurelia HUD showing the same storyline. The 09:10 tick on the chart is lit because the pointer rests on that line in Consilium's chat, and a line labelled CAUSAL SUSPECT runs to the deploy event.](images/aurelia-scene-hud.png)

*Both pictures are from one run: the real Aurelia HUD drawn without a display, its real bus,
and Consilium's chip in a browser served from the app's Windows origin. Not yet run inside the
installed Consilium app on a desktop; see **Not yet verified**.*

## What an AI writes

One closed `scene` fence holding a Scene v1 message. The AIs are told this only while
Aurelia's bus says it is up; otherwise the guidance is left out of their instructions.

````
```scene
{"type":"SCENE_SPAWN","storyline_id":"deploy-4411","title":"Latency spike on the edge gateway",
 "windows":[
  {"id":"metric","component":"chart_diff","title":"Latency","slot":"primary_left","severity":"warning",
   "payload":{"x_axis":["09:00","09:05","09:10","09:15"],"unit":"ms","threshold":40,
    "baseline":{"label":"Prev 7d","values":[12,14,13,12],"style":"ghost"},
    "current":{"label":"Live","values":[13,15,48,52],"style":"solid"}}},
  {"id":"events","component":"timeline","title":"Related events","slot":"secondary_right",
   "payload":{"events":[{"id":"ev_1","ts":"09:10","label":"Deploy v2.4.1","entity_ref":"commit_8a3f"}]}},
  {"id":"next","component":"action_deck","title":"Next step","slot":"bottom_strip",
   "payload":{"prompt":"Roll the deploy back?","actions":[{"id":"rollback","label":"Propose rollback"},{"id":"hold","label":"Keep watching"}]}}],
 "links":[{"from_window":"metric","from_key":"09:10","to_window":"events","to_key":"ev_1","relation":"CAUSAL_SUSPECT"}],
 "briefing":{"beats":[
  {"id":"b1","say":"Latency tripled at ten past nine.","window":"metric","focus_key":"09:10"},
  {"id":"b2","say":"That is the minute deploy two point four point one went out.","window":"events","focus_key":"ev_1"}],
  "sources":[{"label":"Gateway metrics","at":"2026-12-24T09:16:00Z"}]}}
```
````

- **Components:** `chart_diff`, `split_diff`, `entity_card`, `timeline`, `map_pin`,
  `image_canvas`, `action_deck`.
- **Links** tie one named element (a chart tick, a row, an event, a pin) to another in a
  different window. They are what makes resting on one show the others.
- **Briefing** is the order to tell it in. Without one Aurelia writes its own.
- **More messages:** the same `storyline_id` again adds windows or a second dataset;
  `SYNC_FOCUS` points at one element; `SCENE_RESOLVE` folds the storyline into a summary pill.
  A fence may hold up to eight messages as a JSON list.
- **Meaning only.** A scene carries a severity and relation words. It has no field for a
  colour, a font, a link or a command, and a field Aurelia does not know makes the whole scene
  invalid, so the same scene is drawn in whichever theme Aurelia has on. Its text is shown as
  plain characters and never read as markup.

The full field list is Aurelia's: `wire/scene/v1/README.md` in the Aurelia repository.

## What you see in the chat

A chip in place of the fence.

| Chip says | Meaning |
|---|---|
| **Shown in Aurelia** | Aurelia has it. The chip lists the windows by title; click one to see its lines. |
| **Shown in Aurelia · you chose …** | You picked a choice on the HUD. The AI that drew the scene has been told. |
| **Resolved in Aurelia: …** / **Folded away …** | You acknowledged it on the HUD, or it went unanswered until it expired. |
| **Aurelia did not show this: …** | Aurelia refused the scene and says why (two windows with one id, a trace shorter than its axis). |
| **Not on the HUD now** · *Show in Aurelia* | An older message. Scenes are sent by themselves only when their message arrives; the button sends this one. |
| **Aurelia is not running, so this is shown here as text** | Every window is listed in full, with the briefing and the links in words. *Look for Aurelia* checks again at once; Consilium also checks every few seconds. |
| **This scene could not be read: …** | The block is not a valid scene. The reason and the raw text are shown. |

**The pointer goes both ways.** Rest on a line in the chip and Aurelia lights that element and
draws its links. Rest on an element on the HUD and its line lights in the chip, with its name
beside the window title.

**A choice comes back as one line.** Picking a choice in an `action_deck` on the HUD sends the
AI that drew the scene:

```
SCENE-ACTION: {"action_id":"rollback","label":"Propose rollback","storyline_id":"deploy-4411","window":"next"}
```

It is shown in your own message as "↳ chose Propose rollback in Aurelia". It reports what you
picked. It is not an approval: a command or a change the AI proposes next still goes through
Consilium's usual approval. A deck is answered once.

**One voice at a time.** While Consilium is reading replies aloud in a conversation, its scenes
ask Aurelia to caption the briefing and not speak it.

## How it connects

1. When Aurelia starts its scene bus it writes `scene-bus.json` into its own data folder
   (`%LOCALAPPDATA%\Aurelia`, `~/Library/Application Support/Aurelia`,
   `~/.local/share/aurelia`; `AURELIA_HOME` moves it): the address and a token made new each
   time, readable by the signed-in user only.
2. Consilium reads that file (`aurelia_scene.rs`). It follows only `ws://127.0.0.1:<port>`
   with Aurelia's protocol name, and ignores a file that says anything else.
3. The window connects to `ws://127.0.0.1:8765`, greets the bus as the provider `consilium`
   with the token, and from then on passes messages both ways (`aurelia-link.mjs`).
4. Each storyline is named for its conversation on the way out, so two conversations that both
   call theirs `story-1` stay two storylines on the HUD.

Nothing leaves the computer, and no setting has to be turned on: if Aurelia is not running,
none of this is active and a scene reads as text.

| File | Job |
|---|---|
| `src/aurelia-scene-schema.mjs` | Aurelia's schema, copied unchanged |
| `src/scene.mjs` | Check a fence, name storylines, say a scene in words, read a choice |
| `src/aurelia-link.mjs` | The connection to the bus |
| `src/SceneChip.tsx` | The chip, and the one place the app meets the link |
| `src-tauri/src/aurelia_scene.rs` | Find and read the bus file |
| `src-tauri/src/prompt.rs` (`SCENE_GUIDANCE`) | What the AIs are told |

### When Aurelia's contract changes

```sh
node scripts/sync-aurelia-scene.mjs ../Aurelia-HUD---Augmentation-Engine
npm test
```

That re-copies the schema and its fixtures. `tests/scene.test.mjs` checks Consilium's reading
of every fixture against the outcome Aurelia's manifest says it must have.
`tests/aurelia-live.test.mjs` runs the link against Aurelia's real bus when `AURELIA_REPO` and
`AURELIA_PYTHON` are set.

## Limits

- **Port 8765 only.** The app's content policy allows that one local address. If Aurelia is
  started on another port the chip says so and nothing is sent.
- **`tauri dev` is turned away.** Aurelia's bus accepts the installed app's origins
  (`tauri://localhost`, `http://tauri.localhost`), not the dev server's.
- **A stale bus file** left by an Aurelia that crashed makes the AIs get the scene guidance
  with no HUD to draw on. Their scenes then read as text in the chat.
- **After Consilium restarts**, a choice made on the HUD is delivered only if the storyline's
  conversation is the one open.
- **Only choices are reported to the AI.** Closing a window or acknowledging a storyline
  updates the chip and sends no message, so it does not spend a turn.

## Not yet verified

- Inside the installed Consilium app with Aurelia on a real Windows or macOS desktop. The
  checks so far: unit tests, the link against Aurelia's real bus over a socket, and the chip
  in a browser at the app's Windows origin against the real HUD drawn without a display.
- The macOS and Linux app origin (`tauri://localhost`) against the bus. It is on Aurelia's
  allowed list; only `http://tauri.localhost` was exercised.
- An AI writing a scene from the guidance in a live conversation.
