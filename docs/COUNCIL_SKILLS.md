# Shared Council skills

Open **Settings → Tools and terminal → MCP servers**. The existing [MCP client](MCP.md)
handles setup, discovery, approval and results. A new server stays off until you turn it on.
Choose only a trusted local program. Server names are case-sensitive.

## Quant

1. Install [QUANT](https://github.com/noqter/QUANT) using its official release. Choose **Add Quant**.
   Consilium checks the standard Windows installation under `%LOCALAPPDATA%/Programs/QUANT/tools`.
   For a portable copy, select the package’s `mcp.cjs`. On other platforms, use a compatible
   copy of the upstream server with its adjacent `en.json` and Node on the search path.
2. Check the command and arguments. Windows uses the adjacent `node.exe`. Keep `quant` as
   the server name. For file metadata only, optionally put the absolute path to a dedicated,
   non-sensitive folder on the **second** argument line. The default shares no folder.
3. Click **Add the server**, then turn it on and check the tool list. Try asking the Council
   “Use Quant to find an OCR tool” or “Use Quant to check text contrast on #60E5A0.”

| Action | What comes back |
| --- | --- |
| `quant_search` | Desktop utilities matching a keyword, shown in a chat card |
| `quant_color` | RGB, a color swatch and a black or white text recommendation |
| `quant_files` | Filenames in the configured folder, when enabled |
| `quant_inspect` | Size, modification time and SHA-256 of a file in that folder, when enabled |

The [upstream MCP server](https://github.com/noqter/QUANT/blob/main/docs/mcp.md) searches the
desktop catalog. Open a matching utility in QUANT with **Ctrl+K**. Only actions actually listed
by the server can be called through MCP. File names and results can appear in shared chat
history and reach the requesting model. Keep private material out of the folder.

## God’s Eye View via Aurelia

**Pending Aurelia support.** Consilium 0.5.11 implements the client side of the proposed
contract below. It has been tested with a scripted provider. The current Aurelia HUD alone
cannot answer these requests. Consilium does not capture the screen or open a separate network
listener. The existing [scene connection](AURELIA_SCENES.md) continues to display HUD content.

Once a compatible Aurelia build supplies a local MCP command, select **Add Aurelia**, enter
that program and its arguments, save it as `aurelia` and turn it on. Look for **Available
through Aurelia**. If the tool is missing, check the build and refresh the server list.

Ask the Council for a view. Review the query and click **Run** to send it to Aurelia, or
**Deny** to cancel. This step also applies in Auto-run. Aurelia decides what it can share.
Its reply goes back to the requesting AI and into the conversation, which may sync to
linked computers. Only return information approved for that destination.

### Proposed provider contract for Aurelia

Use MCP over standard input and output. Advertise a read-only tool named `gods_eye_view`
with one required argument, `query`, a single line of 1–500 characters. Do not accept
extra arguments. The Council can request a view like this in a message.

```mcp
{"server":"aurelia","tool":"gods_eye_view","arguments":{"query":"Summarize the current appointment view"}}
```

Return a single MCP text block with a JSON object, or the same object as `structuredContent`
without other content. For example, a synthetic appointment could return the following.

```json
{
  "version": 1,
  "title": "Calendar",
  "summary": "One meeting this afternoon",
  "facts": [{"label": "Next meeting", "value": "14:30"}]
}
```

Use plain, single-line strings. Title and summary are required and limited to 120 and 1,200
characters. Include up to 24 optional facts with labels up to 80 characters and values up
to 400. Keep the complete JSON below the 12,000-character MCP output limit. For errors or
refusals, return an MCP error or `isError: true`. Consilium renders only known display fields
from a successful local receipt. Other versions, failed calls and malformed responses stay
as text. Rendering cannot run actions, fetch a URL or send a second request.
