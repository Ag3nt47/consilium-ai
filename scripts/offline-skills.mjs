import { createHash } from "node:crypto";
import { constants, closeSync, fstatSync, lstatSync, openSync, readdirSync, readFileSync, readSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const manifest = JSON.parse(readFileSync(new URL("../docs/offline-skills.json", import.meta.url), "utf8"));
const runbookDir = join(homedir(), ".consilium", "skills");
const runbookName = /^[a-z0-9][a-z0-9-]{0,63}\.md$/;
const limit = 16 * 1024;
const reviewLimit = 24_000; // Unicode characters, as in the desktop handoff.

function listRunbooks() {
  try {
    return readdirSync(runbookDir, { withFileTypes: true })
      .filter((entry) => entry.isFile() && runbookName.test(entry.name))
      .map((entry) => entry.name)
      .sort();
  } catch (error) {
    if (error.code === "ENOENT") return [];
    throw error;
  }
}

function readRunbook(name, reviewed) {
  const path = join(runbookDir, name);
  const before = lstatSync(path, { bigint: true });
  const valid = (info) => info.isFile() && info.size <= BigInt(limit);
  if (!valid(before)) throw new Error("Runbook must be a regular Markdown file up to 16 KiB.");
  // Opening a pathname after listing it is not proof that it is still the same file.
  // Use no-follow where available and check the opened handle and pathname on every platform.
  const same = (info) => valid(info) && ["dev", "ino", "size", "mtimeNs", "ctimeNs"].every((key) => info[key] === before[key]);
  const fd = openSync(path, constants.O_RDONLY | (constants.O_NONBLOCK ?? 0) | (constants.O_NOFOLLOW ?? 0));
  try {
    const stable = () => same(fstatSync(fd, { bigint: true })) && same(lstatSync(path, { bigint: true }));
    if (!stable()) throw new Error("The selected runbook changed while opening. Choose it again.");
    const buffer = Buffer.alloc(limit + 1);
    let offset = 0;
    while (offset < buffer.length) {
      const read = readSync(fd, buffer, offset, buffer.length - offset, null);
      if (read === 0) break;
      offset += read;
    }
    if (offset > limit) throw new Error("Runbook exceeds 16 KiB.");
    if (!stable() || BigInt(offset) !== before.size) throw new Error("The selected runbook changed while reading. Choose it again.");
    if (!reviewed) return buffer.toString("utf8", 0, offset).trim();
    const body = new TextDecoder("utf-8", { fatal: true }).decode(buffer.subarray(0, offset)).trim();
    if (!body || body.includes("\0")) throw new Error("Select nonempty plain-text runbooks for review.");
    return body;
  } finally {
    closeSync(fd);
  }
}

try {
  const [id, ...extra] = process.argv.slice(2);
  const expected = id === "--export-reviewed" ? extra.shift() : undefined;
  const reviewed = id === "--review" || id === "--export-reviewed";
  const batch = reviewed || id === "--export";
  const selected = batch ? [...new Set(extra)] : id ? [id] : [];
  if ((batch ? !selected.length : extra.length) ||
      (id === "--export-reviewed" && !/^[a-f0-9]{64}$/.test(expected ?? ""))) {
    throw new Error("Usage: node scripts/offline-skills.mjs [skill-id | --export skill-id ... | --review skill-id ... | --export-reviewed SHA256 skill-id ...]");
  }

  let runbooks;
  if (selected.length) {
    function entry(name) {
      if (Object.hasOwn(manifest, name)) {
        const { summary, command, guidance } = manifest[name];
        return [`## ${name}`, summary, command, guidance].join("\n");
      }
      runbooks ??= new Map(listRunbooks().map((file) => [`runbook:${file.slice(0, -3)}`, file]));
      const runbook = runbooks.get(name);
      if (!runbook) throw new Error(`Unknown offline skill: ${JSON.stringify(name)}`);
      return [`## ${name}`, readRunbook(runbook, reviewed)].join("\n");
    }
    let markdown = "";
    let chars = 0;
    for (const name of selected) {
      const section = (markdown ? "\n" : "") + entry(name) + "\n";
      if (reviewed) {
        chars += [...section].length;
        if (chars > reviewLimit) throw new Error("Reviewed exports allow 24,000 characters. Choose fewer skills.");
        // Match store::requests_in, including Unicode whitespace such as U+0085.
        if (section.split("\n").some((line) => /^\p{White_Space}*REQUEST:\p{White_Space}*\P{White_Space}/iu.test(line))) {
          throw new Error("Remove lines that would be read as a council request before reviewing this batch.");
        }
      }
      markdown += section;
    }
    if (reviewed) {
      const sha256 = createHash("sha256").update(markdown).digest("hex");
      if (expected && sha256 !== expected) throw new Error("The offline skill batch changed. Review it again before exporting.");
      if (!expected) console.log(JSON.stringify({ ids: selected, chars, bytes: Buffer.byteLength(markdown), sha256, markdown }));
    }
    if (id !== "--review") process.stdout.write(markdown);
  } else {
    for (const [name, { summary }] of Object.entries(manifest)) console.log(`${name}  ${summary}`);
    for (const name of listRunbooks()) console.log(`runbook:${name.slice(0, -3)}  Local Markdown runbook.`);
  }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
