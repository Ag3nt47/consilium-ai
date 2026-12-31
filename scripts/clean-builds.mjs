// Only inspect configured build locations. A job folder can also hold logs,
// backups and scripts, so only individual Cargo profiles are candidates.
import { lstatSync, readFileSync, readdirSync, realpathSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";

const DAY = 24 * 60 * 60 * 1000;
const OUTPUT_DIRS = new Set(["build", "deps", "examples", "incremental", ".fingerprint"]);
const OUTPUT_FILES = new Set([
  ".cargo-lock", ".cargo-artifact-lock", ".cargo-build-lock",
  "consilium", "consilium.exe", "consilium.d", "consilium.pdb",
]);

function plainDirectory(path) {
  return isAbsolute(path) && dirname(path) !== path && lstatSync(path).isDirectory()
    && relative(path, realpathSync.native(path)) === "";
}

export function configuredTargets(dataDir) {
  const targets = new Set();
  let config;
  try {
    config = JSON.parse(readFileSync(join(dataDir, "clean-build-roots.json"), "utf8"));
  } catch (error) {
    if (error.code !== "ENOENT") console.warn("Could not read clean-build-roots.json:", error.message);
    return targets;
  }
  for (const key of ["targets", "jobRoots"]) {
    if (!Array.isArray(config?.[key])) continue;
    for (const path of config[key]) {
      if (typeof path !== "string" || !isAbsolute(path) || resolve(path) !== path) continue;
      try {
        if (!plainDirectory(path)) continue;
        if (key === "targets") {
          targets.add(path);
          continue;
        }
        // One directory level only. Never search a whole drive for caches.
        for (const entry of readdirSync(path, { withFileTypes: true })) {
          if (!entry.isDirectory() || entry.name.startsWith(".")) continue;
          const job = join(path, entry.name);
          targets.add(job);
          targets.add(join(job, "target"));
        }
      } catch { /* A missing or unreadable pool is never a deletion candidate. */ }
    }
  }
  return targets;
}

export function inspectBuild(target, profile, inspectPath, now) {
  try {
    if (!["debug", "release"].includes(profile) || !plainDirectory(target)) return null;
    const path = join(target, profile);
    if (!plainDirectory(path)) return null;
    const info = join(target, ".rustc_info.json");
    const marker = lstatSync(info);
    if (!marker.isFile() || marker.size > 1024 * 1024 ||
        !Number.isFinite(JSON.parse(readFileSync(info, "utf8")).rustc_fingerprint)) return null;
    const entries = readdirSync(path, { withFileTypes: true });
    if (!entries.some(e => e.name === ".cargo-lock" && e.isFile()) ||
        !entries.some(e => e.name === "build" && e.isDirectory()) ||
        !entries.every(e => e.isDirectory() ? OUTPUT_DIRS.has(e.name) : e.isFile() && OUTPUT_FILES.has(e.name))) return null;

    // A CACHEDIR.TAG may be absent when a pre-existing job folder was used
    // as --target-dir. Never remove that folder or any files beside the profile.
    const scan = inspectPath(path, marker.dev);
    if (!scan || now - Math.max(marker.mtimeMs, scan.newestMtimeMs) < DAY) return null;
    return { path, bytes: scan.bytes, category: "idle Cargo build cache", cargo: { target, profile } };
  } catch { return null; }
}
