import { spawnSync } from "node:child_process";
import { constants, accessSync, closeSync, openSync, opendirSync, readSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { delimiter, isAbsolute, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const windows = process.platform === "win32";
const extensions = windows ? (process.env.PATHEXT || ".EXE;.CMD;.BAT;.COM").split(";") : [""];
const searchPaths = (process.env.PATH || "").split(delimiter).filter(isAbsolute);

function onPath(name) {
  return searchPaths.some((directory) => extensions.some((extension) => {
    const candidate = join(directory, name + extension);
    try {
      accessSync(candidate, windows ? constants.F_OK : constants.X_OK);
      return statSync(candidate).isFile();
    } catch {
      return false;
    }
  }));
}

// Match the desktop audit's per-file and direct-dependency limits.
const MAX_MANIFEST_BYTES = 2 * 1024 * 1024;
const MAX_DEPENDENCIES = 128;
const isRecord = value => value !== null && typeof value === "object" && !Array.isArray(value);

// Missing files and unreadable metadata have different meanings in the report.
function readManifest(name) {
  const path = join(root, name);
  try {
    const metadata = statSync(path);
    if (!metadata.isFile() || metadata.size > MAX_MANIFEST_BYTES) return null;
    const file = openSync(path, constants.O_RDONLY | (constants.O_NONBLOCK ?? 0));
    try {
      const bytes = Buffer.alloc(metadata.size + 1);
      let length = 0;
      while (length < bytes.length) {
        const count = readSync(file, bytes, length, bytes.length - length, null);
        if (count === 0) break;
        length += count;
      }
      if (length !== metadata.size) return null;
      // Lossy decoding can make different dependency requests look identical.
      const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
      const value = JSON.parse(decoder.decode(bytes.subarray(0, length)));
      return isRecord(value) ? value : null;
    } finally {
      closeSync(file);
    }
  } catch (error) {
    return error.code === "ENOENT" ? undefined : null;
  }
}

function dependencyName(name) {
  if (name.length > 214) return false;
  const scoped = name.startsWith("@");
  const parts = scoped ? name.slice(1).split("/") : [name];
  return (!scoped || parts.length === 2)
    && parts.every(part => part !== "." && part !== ".." && /^[a-zA-Z0-9._-]+$/.test(part));
}

function version(entry) {
  // This runs without node_modules. Check resolved versions only, never npm ranges or URLs.
  const raw = entry?.version;
  if (typeof raw !== "string" || raw.length > 161) return null;
  const value = raw.replace(/^[vV]/, "");
  if (value.length > 160) return null;
  const parts = /^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+([0-9A-Za-z.-]+))?$/.exec(value);
  if (!parts) return null;
  const [, major, minor, patch, prerelease, build] = parts;
  if ([major, minor, patch].some(n => /^0\d/.test(n) || !Number.isSafeInteger(Number(n)))) return null;
  if ([prerelease, build].some(field => field?.split(".").includes(""))) return null;
  if (prerelease?.split(".").some(id => /^0\d+$/.test(id))) return null;
  return value;
}

// A parent Git process can export another worktree or index. Keep its settings
// out of this status query so it describes the same project as package.json.
const gitLocations = new Set([
  "GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY",
  "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_NAMESPACE", "GIT_IMPLICIT_WORK_TREE",
]);
const gitEnv = { ...process.env };
for (const key of Object.keys(gitEnv)) {
  if (gitLocations.has(windows ? key.toUpperCase() : key)) delete gitEnv[key];
}

// Match the desktop audit: optional locks do not prevent repository fsmonitor hooks.
const git = spawnSync("git", ["--no-optional-locks", "-c", "core.fsmonitor=false", "status", "--porcelain=v1", "--branch", "--untracked-files=no"], {
  cwd: root,
  env: gitEnv,
  encoding: "utf8",
  timeout: 5000,
  maxBuffer: 128 * 1024,
  windowsHide: true,
});
if (git.status === 0) {
  const [branch, ...changes] = git.stdout.trimEnd().split("\n");
  console.log(`Repository: ${branch.replace(/^## /, "").trim()} (${changes.length} tracked changes)`);
} else {
  console.log(`Repository: status unavailable (${git.error?.code || `exit ${git.status}`})`);
}

function auditDependencies() {
  const manifest = readManifest("package.json");
  if (!manifest) return console.log("Dependencies: no readable npm package manifest.");
  const packages = readManifest("package-lock.json")?.packages;
  const entries = new Map();
  let truncated = false;
  let skipped = false;
  for (const section of ["dependencies", "devDependencies"]) {
    const group = manifest[section];
    if (group === undefined) continue;
    if (!isRecord(group)) {
      skipped = true;
      continue;
    }
    for (const [name, requested] of Object.entries(group)) {
      if (!dependencyName(name) || typeof requested !== "string") {
        skipped = true;
      } else if (entries.size >= MAX_DEPENDENCIES && !entries.has(name)) {
        truncated = true;
      } else {
        // One installed package can have separate production and development requests.
        const requests = entries.get(name) ?? [];
        requests.push({ section, requested });
        entries.set(name, requests);
      }
    }
  }
  for (const [name, requests] of entries) {
    const local = readManifest(`node_modules/${name}/package.json`);
    const installed = version(local);
    let status = installed ? `installed ${installed}` : local === undefined ? "missing locally" : "installed version unavailable";
    if (isRecord(packages)) {
      const matches = requests.every(({ section, requested }) => {
        const group = packages[""]?.[section];
        return isRecord(group) && group[name] === requested;
      });
      const locked = version(packages[`node_modules/${name}`]);
      if (!matches || !locked) status += ", lockfile mismatch";
      else if (installed !== locked) status += `, lockfile ${locked}`;
    }
    console.log(`Dependency ${name}: ${status}`);
  }
  if (!isRecord(packages)) console.log("Dependencies: No supported npm lockfile was readable.");
  if (skipped) console.log("Dependencies: Some invalid dependency entries were omitted.");
  if (truncated) console.log("Dependencies: Some direct dependencies were omitted at the audit limit.");
}
auditDependencies();

for (const name of ["git", "gh", "node", "npm", "cargo", "rustc", "python", "python3", "powershell", "pwsh", "claude", "codex", "gemini", "ollama", "llama-server"]) {
  console.log(`Tool ${name}: ${onPath(name) ? "on PATH" : "not found on PATH"}`);
}

const manifests = join(process.env.OLLAMA_MODELS || join(homedir(), ".ollama", "models"), "manifests");
const models = [];
let entriesLeft = 1024;

function inventory(directory, parts = []) {
  const handle = opendirSync(directory);
  try {
    while (entriesLeft > 0) {
      const entry = handle.readSync();
      if (!entry) break;
      entriesLeft--;
      const path = [...parts, entry.name];
      if (entry.isDirectory() && path.length < 4) {
        inventory(join(directory, entry.name), path);
      } else if (entry.isFile() && path.length === 4) {
        const [registry, namespace, model, tag] = path;
        models.push(`${registry}/${namespace}/${model}:${tag}`);
      }
    }
  } finally {
    handle.closeSync();
  }
}

try {
  inventory(manifests);
  console.log(`Ollama inventory: ${models.length} local model manifest(s)${entriesLeft === 0 ? " (scan limit reached)" : ""}.`);
  for (const model of models.sort()) console.log(`  ${JSON.stringify(model)}`);
} catch (error) {
  console.log(`Ollama inventory: ${error.code === "ENOENT" ? "no local manifest directory found" : "manifest directory unreadable"}.`);
}
