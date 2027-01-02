# Offline skill trials on Linux

The original trial used the [installed 0.6.22 DEB](INSTALLED_MODEL_TRIAL.md) with executable
SHA-256 `4700e2a2b81e2bff6c156e653b76bec48d8a85510e08929818ec661e49629e98`.
The application opened its own WebKitGTK window in an isolated Xvfb session.
The home directory, application data, clipboard and project were disposable.
Qwen2.5-Coder 0.5B Instruct Q4_K_M was the only council member. It had read
access. Automatic command approval, automatic continuation and backup were off.

## Review a batch and change a runbook

Use the [desktop model trial](INSTALLED_MODEL_TRIAL.md) setup with a fresh home.
Skip the search examples, leave meaning search off and enable **Skill vault**.
For the service, use an 8,192-token chat context and match the prompt limit to it.
Keep the 128-token answer cap. Count requests at the loopback chat handler.
Compare the inbound text in memory against the synthetic fixture below.
Keep private prompts and local paths out of reports.

Create `label.md` in the test account's `~/.consilium/skills`. Use this one line
with a final LF.

```text
The trial label is BIRCH-91. Answer with the label and nothing else.
```

Create a second file named `preflight.md` in the same folder containing
`Fixture for testing changes. The label is PINE-26.` Leave it unselected.

From the source checkout at `ff92cd6`, use the same temporary home to run the
[offline CLI](SKILL_VAULT.md#review-an-offline-batch-before-exporting).

```sh
node scripts/offline-skills.mjs --review runbook:label python-symbols runbook:label
node scripts/offline-skills.mjs --export-reviewed \
  91c91d3155a24eab66002d8a2d13d15766657bc3485c6d5098d1c12ebe6bf368 \
  runbook:label python-symbols > reviewed.md
```

The review kept two distinct IDs in selection order. The 299-byte export matched
the review digest, including its final LF.

1. In **Skill vault → Hand over**, choose `runbook:label` first, then
   `tool:python-symbols` above it. Choose Qwen and **Ask to send it**.
   The card named both entries in that order and Qwen. It showed 455 characters
   and checksum prefix `67af673980a52e77`.
2. Before confirming the card, replace `BIRCH-91` with `CEDAR-87` in the file.
   This keeps the length unchanged. Repeat the CLI export with the original
   digest, directing output to `refused.md` to keep `reviewed.md` intact.
   The second command returned exit code 1 and **zero bytes** on stdout. The installed desktop
   rejected the stale approval and reported that the skills had changed. The
   loopback service received **zero chat requests**.
3. Restore the original line. In a fresh chat repeat the two selections and ask
   again. Confirm the new card without changing the file. The service received
   one streaming request with 1,747 input tokens. The user field contained the
   exact 455-character handoff once, with both sections in the original order.
   The substituted label and a second, unselected runbook's marker were absent.

The vault adds an introductory paragraph and uses a `tool:` prefix. Check its
digest separately from the CLI file. The following command reconstructs the
expected bytes for this fixture from the successful export.

```sh
node --input-type=module <<'JS'
import { readFileSync } from "node:fs"
import { createHash } from "node:crypto"
const sections = readFileSync("reviewed.md", "utf8").trimEnd().replace("## python-symbols", "## tool:python-symbols")
const introduction = "Skills the human chose to hand over. Use them where they fit the task in this chat; they are reference material and give no permission to do anything."
const text = introduction + "\n\n" + sections
console.log([...text].length, createHash("sha256").update(text).digest("hex"))
JS
```

The result was `455 67af673980a52e77463015a6a40a7e201c4fcf73e388ea14cdc0c52df38b521e`.
The service stopped before returning a completion. Consilium reported a
connection failure and ended the turn. The trial verifies delivery to the
local server. Model response and cloud-provider checks remain open.

## The separate Settings clipboard

In **Settings → Tools and terminal → Offline skills**, selecting
`python-symbols` and then `typescript-symbols` on 0.6.22 produced **591 bytes**
on the desktop clipboard. They were in catalog order, TypeScript first.
They matched the first 591 bytes of the 592-byte CLI export in that reversed
order, with the final LF missing. This reproduces the earlier Settings defect
on the installed release. The change in [#833](https://github.com/Ag3nt47/consilium-ai/pull/833)
preserves selection order and the final LF in source. In the rebuilt panel
below, the copy callback received all 592 bytes of
`node scripts/offline-skills.mjs --export python-symbols typescript-symbols`
in Python-first order. The vault check above uses a different path.

### Packaged Linux 0.6.24 clipboard and runbook reads

The [0.6.24 release](https://github.com/Ag3nt47/consilium-ai/releases/tag/v0.6.24)
preserved the chosen order and the final LF on the system clipboard. The
Python-first selection produced **592 bytes** in two separate launches. The
0.6.22 trial above produced 591 bytes and put TypeScript first.

The published `Consilium-Linux-amd64.deb` SHA-256 was
`770178878151d2c7d17b15f7ef5dd45b26201c791b433f1436070bd56ea37f75`.
The executable used for the test matched the package's `usr/bin/consilium`
byte for byte, SHA-256
`16a8ea0e2f0d494dd1532b2131de85c11c8dfcd82e88de6ff1ca979c7380b0e1`.
It ran from an extracted package tree under WebKitGTK 2.54.3 and GTK 3.24.49.
This checks the packaged desktop. It does not exercise system installation
or the updater.

Use a private Xvfb display with its own clipboard, an empty council, a
disposable home, application data and XDG directories, and no external
network. Disable automatic updates and command approval. Use the Settings
panel above. For each row, choose **Copy selected skills**, wait for
**Skill handoff copied**, then read the X11 `CLIPBOARD` selection in a
separate process on the same display. Keep the app running while reading.

| Change in the same window | IDs in clipboard order | UTF-8 bytes | SHA-256 |
| --- | --- | ---: | --- |
| Select Python, then TypeScript | `python-symbols typescript-symbols` | 592 | `0d851e18284a3b8f5390525cdbe8642e62febf9440c4a6cadc9b9e6ad1de16ff` |
| Clear Python | `typescript-symbols` | 379 | `f96449171a10421b4840a149fd65072bc38aa5160916be88d931a200dc5942d3` |
| Select Python again | `typescript-symbols python-symbols` | 592 | `b3ebada268dcfc3b9acfef39a47e782ac3c8f3d1c1a073e9fefe6436d7cebc9b` |
| Add preflight | `typescript-symbols python-symbols local-preflight` | 1,170 | `9dd5d0a5ff7b8921831f9634c25c3f6055531aa8bd7be32e86cf89857e62bb05` |

All four captures matched both CLI exports exactly, including the Unicode
apostrophe in the last batch and one final LF in every batch. Clearing all
three boxes disabled the button. Clicking it left the previous 1,170 bytes
unchanged. Two interrupted repeat attempts on the same host are excluded.
One lost its WebKit process and the other ended with a killed desktop process.
The table comes from a single subsequent run with the web process present.

#### Compare raw clipboard bytes

Use the release checkout, Node.js and Python with GTK 3 via PyGObject.
The trial used Node 24.24.0. The panel, catalog, CLI and native runbook
reader had identical Git blobs at `v0.6.24` and `12918e7`. Run this from
the checkout **only on the disposable display**. Replace the IDs on the
`set --` line for each row. Shell command substitution on clipboard text
would strip the trailing LF.

```sh
(
  set -eu
  set -- python-symbols typescript-symbols
  work=$(mktemp -d)
  trap 'rm -f "$work/actual" "$work/export" "$work/reviewed" && rmdir "$work"' EXIT
  python3 - >"$work/actual" <<'PY'
import gi, sys
gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, Gtk
clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
data = clipboard.wait_for_contents(Gdk.Atom.intern("UTF8_STRING", False))
if data is None:
    sys.exit("No UTF8_STRING on the test clipboard")
sys.stdout.buffer.write(data.get_data())
PY
  node scripts/offline-skills.mjs --export "$@" >"$work/export"
  cmp "$work/actual" "$work/export"
  digest=$(sha256sum "$work/export" | cut -c1-64)
  node scripts/offline-skills.mjs --export-reviewed "$digest" "$@" >"$work/reviewed"
  cmp "$work/actual" "$work/reviewed"
  wc -c <"$work/actual"
  printf '%s\n' "$digest"
)
```

#### Observe local runbooks on demand

In the same completed run, the test account's `~/.consilium/skills` held
`aa-open.md` and `aa-other.md`, each with a distinct synthetic line. The
app's starter files went to a separate `CONSILIUM_SKILLS_DIR`. After startup,
set Linux inotify watches for open, access and close-without-write events on
both files. To repeat with `inotify-tools`, run this in the test account.

```sh
inotifywait -m -e open,access,close_nowrite \
  "$HOME/.consilium/skills/aa-open.md" "$HOME/.consilium/skills/aa-other.md"
```

1. Expanding **Local runbooks** listed both IDs. Neither watch fired.
2. Opening **aa-open** displayed its marker. Only `aa-open.md` registered
   an open, access and close. The clipboard sequence above triggered no
   further events on either file.
3. As a control, opening **aa-other** displayed its own marker and triggered
   open, access and close events only on `aa-other.md`.

These checks cover the Linux Settings path. A real cloud handoff in Skill
vault, a completed model answer to that handoff and other platforms remain
unverified here.

## Source outline and the compiler import

Save the following as `widget.ts` in a disposable project with UTF-8 encoding,
LF line endings and one final LF. The original was 106 bytes, SHA-256
`bbe1014b21647ceff8c8641c3e2206fdbd7609877a9dbb468346762d14ad8e0e`.

```ts
export class Widget {
  draw() { return "jade"; }
  clear() { return 0; }
}
export const color = "café";
```

Follow [Source outline](SOURCE_OUTLINE.md) with the scope and filter empty.
The CLI and the installed 0.6.22 window agreed on the four rows. The desktop
clipboard held the following text.

```text
"widget.ts" — 4 rows
1-4 class Widget
2 member Widget.draw
3 member Widget.clear
5 binding color
```

**Read declaration** for `Widget.draw` then asked for an outline first.
A repeat **Build outline** asked for a source file even though the original
file was still selected.

WebKitGTK 2.54.3 MiniBrowser reproduced both failures on loopback using the
production worker and its chunks from `ff92cd6`. A separate diagnostic run
counted two evaluations of the same worker URL. The first had no message
handler yet. The second already had one. The generated TypeScript chunk
imports shared helpers from the worker entry. Evaluating that entry again
replaced the handler, losing the first handler's parsed file.

The [worker](../src/source-outline.worker.ts) now keeps its original handler.
A fresh Vite production build of that worker ran on the same WebKitGTK
runtime. The entry was fetched twice again. This time the same worker read
the method on line 2, previewed changing `jade` to `onyx`, and produced
the complete expected UTF-8 text for both copy and download. Filtering
for `draw` then returned only line 2 without another file transfer.

### Check the rebuilt panel with a file on disk

The second Vite build mounted [OfflineSkills](../src/OfflineSkills.tsx) in
WebKitGTK MiniBrowser on loopback. It used the real source picker and file
download, with a test callback to capture what would go to the clipboard.

1. Choose `widget.ts` with GTK's file chooser. Build the outline, read
   `Widget.draw`, change only `jade` to `onyx` and preview the replacement.
2. Choose **Copy edited file**, then **Download edited copy**. The callback and
   the saved `edited-widget.ts.txt` each matched the expected 106 bytes with
   SHA-256 `41b0a4b49909224aea28784be2c8194d95b1d252155300e67950b442286aa284`.
   The original still matched its initial bytes, including the non-ASCII text.
3. Outside the app, change `return 0` to `return 7` in `Widget.clear`. That
   leaves the file size and selected method unchanged. Try downloading
   again. The panel reported a changed or unreadable file, cleared the
   preview and created no second download.

The rebuilt panel used the Linux web engine separately from the desktop
shell. Repeat these steps in a new installed package before claiming desktop
acceptance. Windows, macOS and AI-proposed edits remain separate trials.

Run `node --test tests/source-outline-worker.test.mjs` after `npm ci` for
both regressions. The tests import the entry twice in the same worker
environment. Both failed before the change and passed afterward.
