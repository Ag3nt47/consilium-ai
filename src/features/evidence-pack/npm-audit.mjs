// Local comparison only. Never evaluate ranges, open node paths, or retain report details.
const object = value => value !== null && typeof value === "object" && !Array.isArray(value);
const packageName = value => typeof value === "string" && value.length <= 214 &&
  /^(?:@[a-zA-Z0-9_~.-]+\/)?[a-zA-Z0-9_~.-]+$/.test(value) &&
  value.split("/").every(part => part !== "." && part !== "..");
const exact = value => typeof value === "string" && value.length <= 128 &&
  /^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)*)?(?:\+[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)*)?$/.test(value);

export async function readLocalJson(file, kind) {
  const limit = kind === "audit" ? 8 : 20;
  if (!file || !file.size) throw new Error("Choose a non-empty " + kind + " JSON file.");
  if (file.size > limit * 1024 * 1024) throw new Error("The " + kind + " file exceeds " + limit + " MiB.");
  try {
    const parsed = JSON.parse((await file.text()).replace(/^\uFEFF/, ""));
    if (object(parsed)) return parsed;
  } catch { /* Never expose raw input through a parser message. */ }
  throw new Error("Could not read the " + kind + " file as a JSON object.");
}

function installedVersion(packages, path, name) {
  if (!packages || typeof path !== "string" || path.length > 2048 || /[\\:\x00-\x1F]/.test(path)) return null;
  const parts = path.split("/");
  const index = parts.lastIndexOf("node_modules");
  if (index < 0 || parts.some(p => !p || p === "." || p === "..") ||
    !Object.prototype.hasOwnProperty.call(packages, path)) return null;
  const entry = packages[path];
  const installedName = parts.slice(index + 1).join("/");
  if (!object(entry) || entry.link || installedName !== name ||
    (entry.name !== undefined && entry.name !== name) || !exact(entry.version)) return null;
  return entry.version;
}

export function compareAudit(inventory, report, lock = null) {
  if (!object(report) || report.error != null || report.auditReportVersion !== 2 || !object(report.vulnerabilities)) {
    throw new Error("Choose a successful npm audit JSON report in format 2.");
  }
  if (lock !== null && (!object(lock) || ![2, 3].includes(lock.lockfileVersion) || !object(lock.packages))) {
    throw new Error("Choose a package-lock.json or npm-shrinkwrap.json in format 2 or 3.");
  }
  const byName = new Map();
  let omitted = inventory.omitted, listed = 0;
  for (const [name, version] of inventory.packages) {
    if (!packageName(name) || !exact(version)) { omitted++; continue; }
    if (!byName.has(name)) byName.set(name, new Set());
    const versions = byName.get(name);
    if (!versions.has(version)) { versions.add(version); listed++; }
  }

  const records = Object.keys(report.vulnerabilities);
  if (records.length > 20_000) throw new Error("The audit exceeds 20,000 package records.");
  if (!records.length && report.metadata?.vulnerabilities?.total > 0) {
    throw new Error("The audit summary reports findings but contains no package records.");
  }

  const rows = [];
  let nodes = 0, unresolved = 0, skipped = 0, matches = 0;
  for (const name of records) {
    const record = report.vulnerabilities[name];
    if (!packageName(name) || !object(record) || record.name !== name || !Array.isArray(record.nodes)) {
      skipped++;
      continue;
    }
    nodes += record.nodes.length;
    if (nodes > 50_000) throw new Error("The audit exceeds 50,000 installed paths.");
    const found = new Set();
    if (!record.nodes.length || !lock) found.add(null);
    if (lock) {
      if (!record.nodes.length) unresolved++;
      for (const path of record.nodes) {
        const version = installedVersion(lock.packages, path, name);
        if (!version) unresolved++;
        found.add(version);
      }
    }
    const versions = byName.get(name);
    const preview = versions ? [...versions].slice(0, 4).join(", ") + (versions.size > 4 ? " …" : "") : "";
    for (const version of found) {
      const status = !versions ? "absent" : !version ? "name" : versions.has(version) ? "match" : "different";
      if (status === "match") matches++;
      rows.push({ name, version, inPack: status === "match" ? version : preview, status });
    }
  }
  const rank = { match: 0, different: 1, name: 2, absent: 3 };
  rows.sort((a, b) => rank[a.status] - rank[b.status] || a.name.localeCompare(b.name));
  return { rows, listed, matches, other: inventory.other, omitted, unresolved, skipped, records: records.length, withLock: !!lock };
}
