// Match the exact local journal entry and the unedited frame written by
// runcmd::report. Pasted text, linked messages and edited scripts cannot supply
// both the original command and its result. Preserve output as inert text.
const HEADER = /^Ran command from ([^\r\n]{1,120})'s message \((exit 0, succeeded|exit -?[1-9]\d*, failed|ended by a signal|stopped after \d+ minutes without finishing), (\d+\.\d) s\):$/;
const OPEN = "\n```text\n";
const REF = /\n```\n\(command ref ([^\s#)]+)#(0|[1-9]\d*)\)$/;

export function localCommandReceipt(event, source) {
  if (!source || !event.trigger || !event.id || event.id === source.id ||
      event.kind !== "message" || event.sender !== "human" || event.via || event.source_event ||
      !event.conversation || source.conversation !== event.conversation ||
      !Number.isSafeInteger(source.seq) || !Number.isSafeInteger(event.seq) || source.seq < 0 || source.seq >= event.seq ||
      source.kind !== "message" || !source.sender || ["human", "consilium"].includes(source.sender) ||
      source.via || source.source_event || event.trigger !== source.id ||
      typeof event.text !== "string" || event.text.length > 32768) return null;
  const end = event.text.indexOf("\n");
  const header = HEADER.exec(event.text.slice(0, end));
  const ref = REF.exec(event.text);
  if (!header || !event.text.startsWith(OPEN, end) || !ref || ref[1] !== source.id) return null;
  const [, who, status, elapsed] = header;
  const blockIndex = Number(ref[2]);
  if (!Number.isSafeInteger(blockIndex) || /[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(who)) return null;
  const raw = event.text.slice(end + OPEN.length, ref.index);
  // The runner splits every run of three backticks in output, including a closing fence.
  if (!raw.trim() || raw.includes("```")) return null;
  return { blockIndex, who, status, elapsed, raw, success: status === "exit 0, succeeded" };
}
