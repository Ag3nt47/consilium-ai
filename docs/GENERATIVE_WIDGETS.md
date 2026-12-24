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
| `type` | `chart`, `diff`, `approval`, `tree` or `diagram`. |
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

## Actions

A click never changes anything by itself. It is delivered to the AI that drew the card as one
line in a message from you:

```
WIDGET-ACTION: {"action":"approve_once","payload":{},"version":1,"widget_id":"deploy-gate"}
```

| Type | Actions |
| --- | --- |
| approval | `approve_once`, `approve_session`, `reject` |
| diff | `apply_changes` with `accepted` and `rejected` change ids |
| tree | `pause_task`, `resume_task`, `retry_task` with a `node` id |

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
