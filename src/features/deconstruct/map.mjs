// What the Deconstruct panel works out from a map the engine made. No drawing and no window here.

const short = (id) => { const parts = id.split("/"); return parts.length > 2 ? `…/${parts.slice(-2).join("/")}` : id; };

/** Boxes and arrows of the picture. Tests and documents only take part when their role is asked for. */
export function graphOf(map, roles) {
  const parts = map.parts.filter((part) => !roles || roles.has(part.role)), shown = new Set(parts.map((part) => part.id));
  const ring = new Set(map.circles.flat());
  return {
    nodes: parts.map((part) => ({
      id: part.id, label: short(part.id), detail: `${part.role}, ${part.lines.toLocaleString("en-US")} lines`,
      tone: ring.has(part.id) ? "warn" : part.entries.length ? "info" : ["tests", "documents", "settings"].includes(part.role) ? "off" : "plain",
    })),
    edges: map.links.filter((link) => shown.has(link.from) && shown.has(link.to)).map((link) => ({ from: link.from, to: link.to, label: `${link.count} ${link.count === 1 ? "link" : "links"}: ${link.examples.join("; ")}` })),
  };
}

export const needs = (map, id) => ({ uses: map.links.filter((link) => link.from === id), usedBy: map.links.filter((link) => link.to === id) });

/** Plain sentences on what the map does not hold, so that it is not read as more than it is. */
export function leftOut(map) {
  const { secret, too_big: big, not_text: other, links, folders = [], stopped } = map.skipped, out = [];
  if (stopped) out.push(`The map is not complete: reading stopped at ${stopped}.`);
  if (secret) out.push(`${secret} ${secret === 1 ? "file holds a secret by its name and was" : "files hold secrets by their names and were"} never opened.`);
  if (big) out.push(`${big} ${big === 1 ? "file is" : "files are"} too large to read.`);
  if (links) out.push(`${links} symbolic ${links === 1 ? "link was" : "links were"} not followed.`);
  if (other) out.push(`${other} ${other === 1 ? "file is" : "files are"} not text, or of a kind this map does not know. A copy leaves ${other === 1 ? "it" : "them"} out by default. You can include referenced images when putting the project together.`);
  if (folders.length) out.push(`Folders passed over because of their name: ${folders.join(", ")}.`);
  if (map.not_followed.length) out.push(`Counted, but not read for what they lead to: ${map.not_followed.join(", ")}.`);
  const missing = map.files.reduce((sum, file) => sum + (file.missing?.length ?? 0), 0);
  if (missing) out.push(`${missing} ${missing === 1 ? "name leads" : "names lead"} to a file that is not there.`);
  return out;
}

/** Every package on a list of dependencies, with the parts whose files name it. */
export function usedPackages(map) {
  const seen = new Map();
  for (const item of map.packages) {
    const key = `${item.kind} ${item.name}`;
    if (!seen.has(key)) seen.set(key, { ...item, parts: map.parts.filter((part) => part.packages.includes(item.name)).map((part) => part.id) });
  }
  return [...seen.values()];
}

const TONES = { looks: "good", "runs-code": "info", writes: "info", network: "warn", installs: "warn", publishes: "warn", system: "bad", deletes: "bad", unknown: "off" };
export const effectTone = (effect) => TONES[effect] ?? "off";
