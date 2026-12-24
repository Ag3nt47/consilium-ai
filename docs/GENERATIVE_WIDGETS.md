# Generative widgets

An AI in a Consilium conversation can draw an interactive card in the chat by sending data, not
markup. Consilium checks the data and draws the card itself, in the app's theme.

## Three tiers

1. **Widget** (this document): a `widget` fence holding one JSON object. Checked against its type
   and drawn by Consilium. Nothing the AI sends is run or loaded.
2. **Sandboxed visual**: a `material` fence ([GENERATIVE_MATERIALS.md](GENERATIVE_MATERIALS.md)) or
   an HTML window in the Project Workspace, for a visual no widget type covers. These run in a
   sandbox with no network.
3. **Text**: a widget whose payload fails its checks, or whose drawing fails, is shown as plain
   text with the reason. It never breaks the chat.

## The envelope

````
```widget
{"widget_id":"deploy-gate","type":"approval","version":1,"title":"Deploy to staging",
 "lifecycle_state":"ready","source_run_id":"task-5034",
 "data":{"action":"Push build 0.3.91 to the staging server","risk":"medium"}}
```
````

| Field | Meaning |
| --- | --- |
| `widget_id` | A short name. Posting it again with a higher `version` replaces the card. |
| `type` | One of the types below. |
| `version` | A whole number from 1. |
| `title` | Shown in the card's header. |
| `lifecycle_state` | `loading` (a skeleton, no data needed), `partial`, `ready`, `stale` or `error` (`data.message` says why). |
| `source_run_id` | The task or run the card came from. Shown in the footer. |
| `data` | What the type needs, below. |
| `theme_override` | Optional: `app`, `light` or `dark` for a chart's or diagram's canvas. |

The limit is 128 KiB for one widget.

## Types

- **chart**: `kind` `line`, `area`, `bar` or `scatter`; up to 8 `series`, each with `points`
  (`[x, y]` pairs, up to 500) or, with `categories`, one entry in `values` per category (`null`
  is a gap). Optional `unit`, `x_label`, `y_label`. The card has a hover readout, series you can
  switch off, a palette switch, and CSV and SVG export.
- **diff**: `changes`, each with an `id`, `before` and `after`, and optionally a `heading` and a
  `note`. You accept or reject each one and send the decisions.
- **approval**: `action` and `risk` (`low`, `medium`, `high`), optionally `command`, `details`,
  `blast_radius` and `rollback`. The answer goes to the AI as a message. It does not approve a
  command: a command the AI then runs still follows your Auto-run setting.
- **tree**: `nodes`, each with an `id`, a `label`, and optionally `parent`, `owner`, `status`
  (`queued`, `running`, `paused`, `blocked`, `failed`, `done`) and `note`. Running nodes offer
  Pause, paused ones Resume, failed and blocked ones Retry.
- **diagram**: Mermaid source in `code`, with an optional `caption`.
- **model**: a 3D object built from up to 200 `parts`. Each part has a `shape` and may have a
  `name`, a `position` and a `rotation` (degrees) as `[x, y, z]` with Y up, and a `color`
  (`#rrggbb`). Shapes: `box` (`size`), `sphere` (`radius`), `cylinder`, `cone` and `capsule`
  (`radius`, `height`), `torus` (`radius`, `tube`), `lathe` (a `profile` of `[radius, y]` points
  spun about the Y axis: a tire, a bottle) and `extrude` (an `outline` of `[x, y]` points with a
  `depth`: a plate, a bracket). You can turn and zoom it, and export it as STL or OBJ. The card
  loads no file and no address: the object is only what its parts say.
- **map**: `latitude`, `longitude`, optionally `zoom` (1 to 19) and a `label`. The map is an
  OpenStreetMap frame whose address is built from those numbers alone. It stays offline until you
  choose **Load live map**, which opens it in the Project Workspace.
- **table**: up to 12 `columns` and 300 `rows`, with an optional `caption`. Click a column to
  sort by it. Exports as CSV.
- **kanban**: up to 8 `columns`, each with an `id`, a `title` and `cards` (`id`, `title`,
  optionally `owner`, `note`, `tag`). You can ask for a card to move to another column.
- **timeline**: `items`, each with an `id`, a `label`, a `start` and optionally an `end`
  (`YYYY-MM-DD`), an `owner`, a `status` and `milestone`.
- **matrix**: a grid of results. `columns`, and `rows` with a `label` and one cell per column:
  `pass`, `fail`, `warn`, `skip`, `running` or `none`, or `{ "state", "text" }`.
- **stats**: up to 24 `items` with a `label` and a `value`, optionally a `unit`, a `percent`
  (drawn as a meter), a `state` (`ok`, `warn`, `bad`) and a `note`.
- **poll**: a `question` and up to 12 `options` (`id`, `label`, optional `note`); `multiple`
  lets you pick more than one. Sent once.
- **form**: up to 16 `fields` (`id`, `label`, `kind` of `text`, `textarea`, `number`, `select`
  or `checkbox`, optionally `options`, `value`, `placeholder`, `required`). Sent once, as a chat
  message, so a form whose field asks for a password, key or other secret is refused.
- **steps**: `steps`, each with an `id`, a `title`, a `state` (`done`, `doing`, `todo`,
  `failed`, `skipped`) and optionally the `command` that ran, its `output` and `seconds`.

## Beside the chat

A card that arrives is pinned beside the chat: it takes the larger share of the chat column and
stays put, while the conversation continues in a narrower, smaller column to its right (above
and below instead, when the workspace is open or the window is narrow). Its down arrow sends it
back to its message and gives the chat its full width again. There it is minimized: resting the
pointer on it opens it, and clicking its arrow keeps it open. **Pin** on any card puts it
beside the chat again. A newer version of the pinned card replaces it there; a different card
never pushes it out.

Under a pinned card is a box to ask for a change in your own words ("add a river", "make the
tread deeper"). It goes to the AIs you are asking in the message box, and any of them may answer
by posting the card again with a higher version, including a card another AI made. That is how
a model, a 3D scene or a board is built up by you and the council together.

In the Netrunner theme a card arrives like a command box does: the box first, then its title
typed out, then its contents filling in, with chart lines drawing themselves.

## Actions

A click never changes anything by itself. It is delivered to the AI that drew the card as one
line in a message from you:

```
@claude WIDGET-ACTION: {"action":"approve_once","card":"<message id>~<digest>","payload":{},"version":1,"widget_id":"deploy-gate"}
```

`card` is the message the card is in and a digest of its contents. An answer counts for that card
only: a different card under the same name and version starts unanswered, and two AIs that chose
the same name each get their own answers. The line starts with the handle of the AI that posted
the card (`@claude-msi-agent47` for one on a linked computer), so no other AI answers for it.

The line counts as your click only when it is the whole message. The same text in a command's
output, a quotation or an AI's message is ignored.

| Type | Actions |
| --- | --- |
| approval | `approve_once`, `approve_session`, `reject` |
| diff | `apply_changes` with `accepted` and `rejected` change ids |
| tree | `pause_task`, `resume_task`, `retry_task` with a `node` id |
| kanban | `move_card` with a `card` id and the column id in `to` |
| poll | `vote` with the chosen `options` |
| form | `submit` with the field `values` |
| steps | `retry_step` with a `step` id |
| every type | `request_change` with your own words in `text` |

Consilium refuses an action the card's type does not list, an action on a card that a newer
version has replaced, a second answer to an approval or a diff, and a repeat of an action already
sent. What was sent is read back from the conversation, so this holds after a restart and on a
linked computer.

## Theme

The card's frame (border, header, badges, buttons, footer) uses the app's theme. A chart's or
diagram's canvas follows the theme too, and its palette button switches it to a fixed light or
dark palette for a preview or an export.

The Project Workspace is the other way round: what it shows keeps its own colours. The Preview
button in the workspace's header chooses which palette a page that has both a light and a dark
one uses there: Native (this computer's setting), App theme, Light or Dark.

## Adding a type

A type is one entry in `WIDGET_TYPES` in `src/genui.mjs` (a check that tidies and bounds its
data, the actions it may send, and how it says itself as text), a component in
`src/WidgetCard.tsx`, a line in the AI guidance in `src-tauri/src/prompt.rs`, and tests in
`tests/genui.test.mjs`, including payloads that must fall back to text.
