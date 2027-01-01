// Compare a snapshot of a shared chat in memory. A pasted receipt is untrusted data.
// It is never written to the journal, passed to an AI or used as approval evidence.
const VERSION = 1;
const NODE = /^[A-Za-z0-9._-]{1,64}$/;
const ID = /^[A-Za-z0-9._-]{1,128}$/;
const HEX = /^[a-f0-9]{64}$/;
const MAX_EVENTS = 4096;
export const MAX_RECEIPT_CHARS = 600_000;
const invalid = () => new Error("Paste a complete Consilium audit receipt.");
const hex = bytes => Array.from(bytes, byte => byte.toString(16).padStart(2, "0")).join("");

async function fingerprint(...fields) {
  if (!globalThis.crypto?.subtle) throw new Error("This window cannot calculate receipt fingerprints.");
  const data = new TextEncoder().encode(JSON.stringify(["consilium-audit-v1", ...fields]));
  return hex(new Uint8Array(await crypto.subtle.digest("SHA-256", data)));
}

// Imported messages omit some executable directives, so use the shared text on both sides.
// Proof notes are deliberately rewritten on import. Compare only their source and type.
function recordType(event, received) {
  if (event.kind === "message") {
    const audit = (event.sender === "human" && /^(Approved|Denied):/.test(event.text.trimStart()))
      || /^\s*(?:REQUEST|ADD_AI):[ \t]*\S/im.test(event.text);
    return audit ? "message" : "anchor";
  }
  if (event.kind !== "system" || event.sender !== "consilium") return null;
  if (event.text.startsWith(received ? "Peer cloud review outcome: " : "Cloud review outcome: ")) {
    try {
      const proof = JSON.parse(event.text.split("\n", 1)[0].replace(/^[^:]*: /, ""));
      if (proof?.completed === true && ["approve", "deny"].includes(proof.action)) return "review";
    } catch { return null; }
  }
  if (event.text.startsWith(received ? "Auto-continue: the peer auto-approved" : "Auto-continue: auto-approved")
      && event.text.includes(received ? "\nPeer auto-approval request refs: " : "\nAuto-approval request refs: ")) return "approval";
  return null;
}

function records({ events, conversation, local, peer }, received) {
  if (!conversation || !NODE.test(local) || !NODE.test(peer) || peer === local) throw new Error("Select a linked computer.");
  const prefix = `ev:${peer}/`;
  const found = new Map();
  for (const event of events) {
    if (event.conversation !== conversation) continue;
    if (received ? !event.via || !event.source_event?.startsWith(prefix) : event.source_event != null) continue;
    const type = recordType(event, received);
    if (!type) continue;
    const id = received ? event.source_event.slice(prefix.length) : event.id;
    if (!ID.test(id) || found.has(id)) throw new Error("A source event has an invalid or repeated identity.");
    found.set(id, { id, type, event });
    if (found.size > MAX_EVENTS) throw new Error("This chat exceeds the 4,096-record comparison limit.");
  }
  return Array.from(found.values());
}

async function snapshot(scope, received, salt) {
  const { local, peer } = scope;
  const rows = records(scope, received);
  const pair = await fingerprint(salt, "direction", received ? peer : local, received ? local : peer);
  const result = [];
  for (let start = 0; start < rows.length; start += 32) {
    result.push(...await Promise.all(rows.slice(start, start + 32).map(async ({ id, type, event }) => ({
      key: await fingerprint(pair, "id", id),
      value: type === "anchor" ? null : type === "message"
        ? await fingerprint(pair, id, type, event.sender, event.text)
        : await fingerprint(pair, id, type),
      seq: event.seq, type,
    }))));
  }
  return { pair, result };
}

export async function createAuditReceipt(scope) {
  const salt = hex(crypto.getRandomValues(new Uint8Array(32)));
  const { pair, result } = await snapshot(scope, true, salt);
  if (!result.length) throw new Error("No records from that computer are loaded in this chat.");
  const rows = result.map(({ key, value }) => [key, value]).sort(([a], [b]) => a.localeCompare(b));
  return JSON.stringify({ version: VERSION, salt, pair, rows });
}

function parseReceipt(text) {
  if (typeof text !== "string" || text.length > MAX_RECEIPT_CHARS) throw invalid();
  let data;
  try { data = JSON.parse(text); } catch { throw invalid(); }
  const digest = value => typeof value === "string" && HEX.test(value);
  if (data?.version !== VERSION || !digest(data.salt) || !digest(data.pair) || !Array.isArray(data.rows)
      || data.rows.length < 1 || data.rows.length > MAX_EVENTS || Object.keys(data).length !== 4) throw invalid();
  const rows = new Map();
  for (const row of data.rows) {
    if (!Array.isArray(row) || row.length !== 2 || !digest(row[0]) || (row[1] !== null && !digest(row[1])) || rows.has(row[0])) throw invalid();
    rows.set(row[0], row[1]);
  }
  return { ...data, rows };
}

export async function compareAuditReceipt(scope, text) {
  const remote = parseReceipt(text);
  const { pair, result } = await snapshot(scope, false, remote.salt);
  if (pair !== remote.pair) throw new Error("This receipt is for a different pair or direction.");
  // Mirror-local conversation IDs differ. Require at least one shared source identity.
  if (!result.some(row => remote.rows.has(row.key))) throw new Error("No source IDs overlap. Check the two chats and loaded history.");
  const report = { matching: 0, proofIds: 0, changed: [], missing: [], onlyThere: 0 };
  for (const { key, value, seq, type } of result) {
    const other = remote.rows.get(key);
    remote.rows.delete(key);
    if (value === null && other == null) continue;
    if (other === undefined) report.missing.push(seq);
    else if (other !== value) report.changed.push(seq);
    else if (type === "message") report.matching++;
    else report.proofIds++;
  }
  for (const value of remote.rows.values()) if (value !== null) report.onlyThere++;
  return report;
}
