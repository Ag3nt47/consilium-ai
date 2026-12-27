// What the window does with drafts: the text an AI has written so far, sent while it is still
// writing (src-tauri/src/draft.rs). A draft is only looked at. Cards, command boxes and requests
// in it are not drawn, because nothing half written may be run, answered or approved; the
// finished message has them.
import { fencedBlocks } from "./commands.ts";
import { isComputerControl } from "./computer-control.mjs";
import { isWidgetEditLanguage, isWidgetLanguage } from "./genui.mjs";
import { isMaterialLanguage } from "./materials.mjs";
import { isMcpCall } from "./mcp.mjs";
import { isSceneLanguage } from "./scene.mjs";
import { isStatusLanguage } from "./status-boxes.mjs";

/** @returns {Record<string, string>} each AI's draft by its id, for one conversation */
export function withDraft(drafts, conversation, draft) {
  if (draft.conversation !== conversation) return drafts;
  if (draft.text) return drafts[draft.agent] === draft.text ? drafts : { ...drafts, [draft.agent]: draft.text };
  return withoutDraft(drafts, draft.agent);
}

export function withoutDraft(drafts, agent) {
  if (!(agent in drafts)) return drafts;
  const { [agent]: _, ...rest } = drafts;
  return rest;
}

/** Only the AIs still answering can be writing. */
export function draftsOfTurn(drafts, turn) {
  if (turn.state !== "running") return Object.keys(drafts).length ? {} : drafts;
  const stopped = Object.keys(drafts).filter((agent) => turn.agents && !turn.agents.includes(agent));
  return stopped.reduce(withoutDraft, drafts);
}

function placeholder(fence) {
  if (isWidgetLanguage(fence.lang)) return "Drawing a card";
  if (isWidgetEditLanguage(fence.lang)) return "Changing a card";
  if (isSceneLanguage(fence.lang)) return "Preparing a HUD scene";
  if (isMaterialLanguage(fence.lang)) return "Preparing a file";
  if (isStatusLanguage(fence.lang)) return "Updating a status box";
  // These two decide by the finished block, so they are asked as if it were.
  if (isMcpCall({ ...fence, closed: true })) return "Asking for a tool";
  if (isComputerControl({ ...fence, closed: true })) return "Asking to use the computer";
  return null;
}

/** The parts of a draft in order: text, code, and a line in place of what is drawn when finished. */
export function draftParts(text) {
  const lines = text.split("\n");
  const parts = [];
  let from = 0;
  const say = (to) => {
    const said = lines.slice(from, to).join("\n").replace(/^\n+|\n+$/g, "");
    if (said) parts.push({ kind: "text", text: said });
  };
  for (const fence of fencedBlocks(text)) {
    say(fence.start);
    const drawn = placeholder(fence);
    parts.push(drawn ? { kind: "drawn", text: drawn, closed: fence.closed } : { kind: "code", text: fence.code, lang: fence.lang });
    from = fence.end + 1;
  }
  say(lines.length);
  return parts;
}
