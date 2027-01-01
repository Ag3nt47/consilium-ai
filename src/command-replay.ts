import { fencedBlocks, shellName, type Fence } from "./commands.ts";
import { localCommandReceipt, type LocalEvent, type LocalReceipt } from "./local-command-receipt.mjs";

export interface ReplayStep extends LocalReceipt {
  id: string;
  seq: number;
  at: number;
  shell: string;
  code: string;
}

export type RecordEvent = LocalEvent & { ts: number };

/** Read only this chat's local journal in sequence order. A repeated id or two
 * receipts claiming the same box cannot give an unambiguous history. */
export function commandReplay(conversation: string, events: readonly RecordEvent[]) {
  const byId = new Map<string, RecordEvent | null>();
  const reports: RecordEvent[] = [];
  for (const event of events) {
    if (!conversation || event.conversation !== conversation || event.via || event.source_event) continue;
    byId.set(event.id, byId.has(event.id) ? null : event);
    if (event.sender === "human" && event.kind === "message" && event.trigger && event.text.startsWith("Ran command from ") && event.text.includes("\n(command ref ")) {
      reports.push(event);
    }
  }
  const boxes = new Map<string, Fence[]>();
  const steps = new Map<string, ReplayStep | null>();
  for (const event of reports) {
    const source = byId.get(event.trigger!);
    if (!byId.get(event.id) || !source || source.text.length > 512 * 1024) continue;
    const saved = localCommandReceipt(event, source);
    if (!saved) continue;
    let blocks = boxes.get(source.id);
    if (!blocks) {
      blocks = fencedBlocks(source.text);
      boxes.set(source.id, blocks);
    }
    const block = blocks[saved.blockIndex];
    const shell = block?.closed ? shellName(block.lang) : null;
    if (typeof shell !== "string" || !block.code.trim() || block.code.length > 65536) continue;
    const key = `${source.id}#${saved.blockIndex}`;
    steps.set(key, steps.has(key) ? null : { ...saved, id: event.id, seq: event.seq, at: event.ts, shell, code: block.code });
  }
  const ordered = Array.from(steps.values()).filter((step): step is ReplayStep => !!step)
    .sort((a, b) => a.seq - b.seq || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  return { steps: ordered, skipped: reports.length - ordered.length };
}
