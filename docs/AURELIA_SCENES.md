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
| Send one of its own cards to the HUD when you ask, as a scene of one window (see **Cards on the HUD**) | Draw the card there. Aurelia draws it with its own component, in its own theme |

![The chat chip for a scene that Aurelia is showing. Its status reads "Shown in Aurelia · you chose Propose rollback", the windows are listed by title, and under it the choice appears as a line in the chat.](images/aurelia-scene-chip.png)

![The Aurelia HUD showing the same storyline. The 09:10 tick on the chart is lit because the pointer rests on that line in Consilium's chat, and a line labelled CAUSAL SUSPECT runs to the deploy event.](images/aurelia-scene-hud.png)

*Both pictures are from one run: the real Aurelia HUD drawn without a display, its real bus,
and Consilium's chip in a browser served from the app's Windows origin. A separate
[installed Linux trial](INSTALLED_WORKFLOW_TRIAL.md) used a simulated HUD peer.*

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
  `image_canvas`, `action_deck`. The contract also holds the twelve components that carry
  Consilium's cards (see **Cards on the HUD**). The AIs are not told to write those in a scene:
  an AI draws a card as a `widget`, and you decide whether it goes to the HUD.
- **Links** tie one named element (a chart tick, a row, an event, a pin) to another in a
  different window. They are what makes resting on one show the others.
- **Briefing** is the order to tell it in. Without one Aurelia writes its own.
- **More messages:** the same `storyline_id` again adds windows or a second dataset;
  `SYNC_FOCUS` points at one element; `SCENE_RESOLVE` folds the storyline into a summary pill.
  A fence may hold up to eight messages as a JSON list.
- **Storyline names.** Consilium reserves the lowercase prefix `card.` for cards and
  snapshots you send to the HUD. If any message in a scene block uses that prefix, the
  whole block stays in chat with an explanation. Use a name like `deploy-4411` instead.
  This also applies when reopening an older scene.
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

**A choice comes back as one line.** Consilium addresses the reply to the AI that posted
that particular `action_deck`, even if another AI added a window to the same storyline.
For example, a choice sent to the local GPT in response to message `e1` looks like this.

```
SCENE-ACTION: {"storyline_id":"deploy-4411","window":"next","action_id":"rollback","label":"Propose rollback","recipient":{"agent":"gpt","event":"e1","node":"","handle":"@gpt"}}
```

It is shown in your own message as "↳ chose Propose rollback in Aurelia". It reports what you
picked. It is not an approval: a command or a change the AI proposes next still goes through
Consilium's usual approval. A deck is answered once.

The reply stays in its original chat and can sync with linked computers. For a linked AI,
Consilium checks the original computer and its current AI handle. If the author is unavailable,
the deck has changed or the window closes during the check, the choice stays unsent. After
reconnecting, use **Show in Aurelia** to present the deck again.

When you reopen a chat, Consilium checks which computer supplied each linked card or
deck before counting its saved answer. If the answer was local to the computer that
wrote it, the synced message identifies that computer. Older answers without a recipient
still use the original matching rules.

**One voice at a time.** While Consilium is reading replies aloud in a conversation, its scenes
ask Aurelia to caption the briefing and not speak it.

## Cards on the HUD

A card an AI drew in the chat (`docs/GENERATIVE_WIDGETS.md`) can be opened as a window on the
HUD. That is your choice, card by card: **Show on HUD** on the card, in its message or pinned
beside the chat. The AIs are told nothing new and write cards as they always did.

The button is there only while Aurelia's bus has greeted Consilium and the card is of a kind
Aurelia has a window for. If Aurelia is not running there is no button, and nothing is kept to
send later.

**Following a card on both screens.** After you choose **Show on HUD**, rest the pointer
on a poll option, form field, proposed change or approval button. The same element lights up
in Aurelia. Tab to a control in Consilium to point to it from the keyboard. In the other
direction, the HUD pointer draws a dashed outline in the open card in chat or beside it.
Focus messages carry the element's key only. They never send what you typed, move keyboard
focus, submit a form, vote or approve anything.

**Sending a diagram as a picture.** After a Mermaid diagram finishes rendering, choose
**Send snapshot to HUD** to send a still PNG through the local Aurelia link. The picture
includes visible labels. Consilium sends the card's title, ID and version with it. The
Mermaid source and card caption stay in Consilium. A version badge shows which snapshot
you sent. Send another snapshot to replace it after an edit. A snapshot has no controls,
pointer targets or automatic updates.

Consilium draws the PNG locally from the rendered SVG, with a dark background. Diagrams
that depend on external resources, embedded images or HTML cannot be captured. Large
images are scaled down to fit Aurelia's limits of 4096 pixels per side and 2 MiB per image.
If the picture still exceeds the limit, the card explains why sending failed.

**Sending a 3D model as a picture.** Turn or zoom the model to frame your view, then
choose **Send snapshot to HUD**. Pause an animation first if you want a particular pose.
The picture uses the same size limits as a diagram. Only the still picture, card title,
ID and version go to Aurelia. The model file, part names, notes and sound stay in Consilium.
Remove any personal skin image and wait for exports to finish before sending. To take
another picture of the same version, close its HUD window first. Changing the view or
receiving a new model version never sends another picture automatically.

**What goes.** One card is one storyline of one window. The translation is Aurelia's
(`scene_from_card` in its `aurelia/spatial/cards.py`); `src/card-scene.mjs` is the same few
lines in JavaScript and is held to the Python's output card by card.

| Card | Window on the HUD | What changes on the way |
|---|---|---|
| `chart`, `table`, `stats`, `steps`, `kanban`, `tree`, `matrix`, `poll`, `diff` | the component of the same name | A chart's series are written per category (`values`) or as `[x, y]` `points`, as an AI writes them |
| `form` | `form` | The button's words go as `submit_label` |
| `approval` | `approval` | `risk` also sets the window's severity: low `info`, medium `warning`, high `critical` |
| `timeline` | `schedule` | Aurelia already had a `timeline` of another kind |
| `map` | `map_pin` | One pin at the card's place, named by its `label` or else its title. `zoom` is not carried |
| `diagram` | Manual snapshot via `image_canvas` | The live card translation excludes Mermaid. Consilium can send a still picture separately. |
| `model` | Manual snapshot via `image_canvas` | A single frame from the local 3D viewer. Rotate and animate the model in Consilium. |
| `dashboard` | not carried | It arranges other cards and holds no data of its own. Each card in it can be shown on the HUD by itself |

- The card's id is the window's id, its title the window's title, and its `version` the
  window's `version`. Live cards name the task they came from (`source_run_id`) as the scene's source.
  Snapshots omit it.
- A card marked out of date goes with the severity `neutral`. A light or dark choice made on
  the card does not go: Aurelia draws every window in its own theme.
- A card that is still loading or that failed has no window, so it has no button. If a later
  version of a card on the HUD is one of those, it is not sent and the window keeps what it
  shows; the card in the chat says so.
- The storyline is named `card.` and the card's id (a long id is cut and given a short
  fingerprint), and for its conversation like every other storyline.
- Aurelia checks the card again when it arrives and is stricter in a few places (a number
  beyond ±1e18, a day that is not on the calendar). A card it refuses stays in the chat and
  says why: **Aurelia did not show this: …**

**A newer version changes a live card where it stands.** While a live card is on the HUD, a newer
version that arrives in its conversation, written out whole or made by a `widget-edit`, is
sent to the same storyline and window, and Aurelia redraws the window in place. This lasts
until the window goes: you close it on the HUD, Aurelia folds it away, Aurelia quits, or
Consilium does. Nothing is remembered across a restart of Consilium.

If a different message or changed card reuses the same ID and version, the earlier
window stays on the HUD. Consilium clears its highlight and ignores pointers and answers
from it. Close that window to show the replacement, or send a higher version to update
the window in place.

**An answer on the HUD is the card's own answer.** Aurelia reports it, Consilium reads it
against the card that was sent, and it leaves by the path a click on the card in the chat
takes: the same checks, then the same line to the AI that drew the card, shown as your own
message. The AI cannot tell which surface you used.

| Card | Answer on the HUD | Line the AI gets |
|---|---|---|
| `poll` | the options picked | `WIDGET-ACTION: {"action":"vote","payload":{"options":[…]},…}` |
| `form` | what was entered | `WIDGET-ACTION: {"action":"submit","payload":{"values":{…}},…}` |
| `diff` | each change accepted or rejected | `WIDGET-ACTION: {"action":"apply_changes","payload":{"accepted":[…],"rejected":[…]},…}` |
| `approval` | approve once, approve for the session, or reject | `WIDGET-ACTION: {"action":"approve_once","payload":{},…}` |

- **An approval answered on the HUD approves and runs nothing**, exactly as on the card in the
  chat. It is your reply to the AI that asked. A command the AI then runs still follows your
  Auto-run setting, and Consilium's own approval of a command is not touched by it.
- **A replaced version takes no answer.** If a newer version of the card is in the chat, an
  answer given in the older one on the HUD is refused as it is in the chat, and so is a second
  answer to a card already answered. The card in the chat says what was not sent.
- **A form keeps its rules.** A form that asks for a password, key or other secret is refused
  as a card, so it never reaches the HUD. An answer must hold a value for every field and for
  nothing else, each of its field's kind, within the lengths the form in the chat allows (300
  characters for a line, 2,000 for a block), with every required field filled; the whole
  answer is at most 4,000 characters, as in the chat.
- **Anything else is refused whole.** A report must be a `USER_ACTION` within the contract's
  bounds: only its six fields; a `version` from 1 to 1,000,000; a `payload` of at most 8 named
  values, each a text of at most 2,000 characters, a number, true or false, a list of at most
  64 ids, or one flat set of at most 32 such plain values; at most 4,000 characters as compact
  JSON. It must name the storyline, the window and the version of a card Consilium sent, an
  answer that kind of card gives on the HUD, and ids the card holds. A report that fails any
  of this sends nothing, and nothing in it is trimmed into shape.
- The other things a card can ask for (move a board card, pause or retry a task, retry a
  step, ask for a change in your own words) are given on the card in the chat.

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

A greeting has five seconds to finish. If the socket fails or the greeting times out,
Consilium drops the connection immediately and checks the bus file again in three seconds.
It also checks again after three seconds if the token is stale. Other refusals, including
a different scene protocol announced by the bus, wait twenty seconds. Late greetings,
pointer changes and answers from a retired socket cannot reach the replacement session.

`node --test tests/aurelia-link.test.mjs tests/card-hud.test.mjs tests/scene.test.mjs`
checks this behavior with simulated sockets and timers, including a missing close event,
a failed greeting send and delayed answers after reconnection. In the
[installed Linux trial](INSTALLED_WORKFLOW_TRIAL.md), Consilium 0.6.22 rejoined the real
bus after a restart and token change. A scene choice reached the author after reconnecting.
Repeat this check on the release containing the newer socket recovery changes.

Nothing leaves the computer, and no setting has to be turned on: if Aurelia is not running,
none of this is active and a scene reads as text.

| File | Job |
|---|---|
| `src/aurelia-scene-schema.mjs` | Aurelia's schema, copied unchanged |
| `src/scene.mjs` | Check a fence, name storylines, say a scene in words, read a choice or an answer |
| `src/aurelia-link.mjs` | The connection to the bus |
| `src/SceneChip.tsx` | The chip, and the one place the app meets the link |
| `src/card-scene.mjs` | A card as a scene of one window, and an answer on the HUD as the card's action |
| `src/diagram-hud.mjs` | Make a bounded PNG from a rendered diagram or model frame and check its `image_canvas` scene |
| `src/card-hud.mjs` | Which cards are on the HUD: updates in place, answers, and when a card has gone |
| `src/WidgetCard.tsx` | The **Show on HUD** button, and the card's own way out for an answer |
| `src-tauri/src/aurelia_scene.rs` | Find and read the bus file |
| `src-tauri/src/prompt.rs` (`SCENE_GUIDANCE`) | What the AIs are told |

### When Aurelia's contract changes

```sh
node scripts/sync-aurelia-scene.mjs ../Aurelia-HUD---Augmentation-Engine
npm test
```

That re-copies the schema and its fixtures. `tests/scene.test.mjs` checks Consilium's reading
of every fixture against the outcome Aurelia's manifest says it must have. The schema is never
edited here: if it uses a rule the small reader in `src/scene.mjs` does not know, the reader
is taught the rule.

When the cards or their translation changed, also write down again what Aurelia's Python makes
of each of its example cards, and change `src/card-scene.mjs` until it says the same:

```sh
AURELIA_PYTHON=python3 node scripts/aurelia-card-scenes.mjs ../Aurelia-HUD---Augmentation-Engine
node --test tests/card-scene.test.mjs
```

`tests/aurelia-live.test.mjs` runs when `AURELIA_REPO` and `AURELIA_PYTHON` are set: the link
against Aurelia's real bus, and Consilium's cards on Aurelia's real HUD drawn without a display
(shown, updated in place, answered by clicks in the HUD's windows, closed).

With Playwright and Chromium installed, `node scripts/check-card-hud-ui.mjs` checks focus
in both directions and captures a real Mermaid diagram using an in-memory Aurelia link.
It checks that the PNG decodes, newer versions wait for a click and closing a window
clears its status.

### Scene bus origin check

On 2027-01-01, Consilium's scene link completed three round trips over loopback against
[Aurelia's bus at 286a3a8](https://github.com/Ag3nt47/Aurelia-HUD---Augmentation-Engine/blob/286a3a821f503806a8dee16a357f9079b986be06/aurelia/spatial/wire_bus.py).
The bus observed `tauri://localhost`, `http://tauri.localhost` and a client without an
`Origin` header in separate sessions. Checking the header after authentication matters
because the bus also accepts clients that omit it. The development origin from
`tauri.conf.json` (`http://127.0.0.1:1420`) received HTTP 403 before the greeting.

Each session sent a four-window scene, received focus and a choice from a stand-in HUD,
checked the author and choice, confirmed rejection of a duplicate window and resolved
the original scene. The test uses a temporary Aurelia home and synthetic data.

To repeat the bus check without PySide6, leave port 8765 free and run the following
from Consilium. The Linux run used Node 24.24.0, Python 3.12.16, websockets 16.0 and
Pydantic 2.13.4. Expect three passes and zero skips.

```sh
AURELIA_REPO=../Aurelia-HUD---Augmentation-Engine AURELIA_PYTHON=python3 \
  node --test --test-name-pattern="a scene from Consilium" tests/aurelia-live.test.mjs
```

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
- **A card stays on the HUD until you close it.** Its scene asks Aurelia not to fold it away
  (`ttl_seconds: null`), where an AI's own storyline folds after five minutes unanswered. This
  needs Aurelia's bus from 2026-12-25 or later: an older one forgot any storyline at its time
  whatever the HUD still showed, and then dropped an answer given in it without a word.
- **Six storylines are open on the HUD at once.** Each card is one. Aurelia holds a seventh in
  its dock and does not open its window; Consilium still says the card is on the HUD.
- **A card on the HUD is updated while its conversation is the open one.** A newer version
  that arrives while you are in another conversation is sent when you come back. An answer on
  the HUD is delivered to the card's conversation whichever one is open.
- **Card focus covers polls, forms, diffs and approvals.** Other card types, dashboard cells
  and separate dock views do not follow the pointer. A highlight clears when the card is
  replaced, closed on the HUD or disconnected. Scene v1 focus messages have no version.
  A delayed pointer can still light a key reused in a newer version.

## Installed checks and remaining work

The [installed Linux trial](INSTALLED_WORKFLOW_TRIAL.md) exercised the app origin
`tauri://localhost` against Aurelia’s real bus with a simulated HUD peer. It also checked
a poll answered while a different chat was open. The answer reached the poll’s own chat
once, even when repeated.

The earlier checks compared card translation with Aurelia’s Python for 32 examples.
Six kinds of card (chart, table, vote, form, diff and approval) reached the real HUD
drawn without a display, updated in place and accepted clicks. A browser at the Windows
app origin also exercised the button, update and answer against that HUD.

### Windows storyline trial

On January 2, 2027, two hosted Windows runs verified the release tags and SHA-256
digests for Consilium 0.6.26 and Aurelia 0.7.4. The installed Aurelia storyline
process hosted its own bus. Consilium's installed CLI received a scene through a
loopback provider, and the desktop app sent it to Aurelia.

The [scripted control](https://github.com/Ag3nt47/consilium-ai/actions/runs/53288532379/job/165027402633)
offered **Summarize** and **Expand**. In the [local model run](https://github.com/Ag3nt47/consilium-ai/actions/runs/53294683018/job/165046697103),
Qwen2.5-Coder 0.5B Instruct Q4_K_M generated the entire fenced scene on CPU.
The [model driver](https://github.com/Ag3nt47/consilium-ai/blob/b07ab25f20f2aa8b9fcd15cf232c4437281e0a16/scripts/windows-aurelia-model.mjs)
passed the synthetic user request with a short test instruction. A grammar fixed
the structure and identifiers, limited the button verbs and bounded the text.
Qwen supplied the question and labels. The driver had no scripted fallback.

The [Qwen trial](https://github.com/Ag3nt47/consilium-ai/blob/b07ab25f20f2aa8b9fcd15cf232c4437281e0a16/scripts/windows-aurelia-hud.py)
checked the response digest, matched the complete scene to the saved message
and compared the question and both labels with the rendered deck.

In each run the driver clicked both options on a visible 278 × 125 Qt action deck.
Only the first reached the original chat, event and author as a `SCENE-ACTION`.
The provider acknowledged it once with a scripted reply. Both runs logged a
Windows recovery launcher timeout. Both apps exited normally, the project stayed
empty and the final journal check found no duplicate.

## Not yet verified

- Scene generation using Consilium's ordinary guidance alone.
- Disconnecting and reconnecting the installed Windows HUD with the newer socket checks.
- Cards on a physical desktop and replies to cards or scenes from a linked author.
- The installed macOS webview's connection to the bus and its actual origin header.
