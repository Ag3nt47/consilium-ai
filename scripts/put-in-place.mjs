// Puts a finished build where Consilium looks for it, without ever losing the one that is there.
import { existsSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";

/**
 * Moves the folder `made` to `place`. What was there waits beside it until the new one is in, and
 * comes back when that fails. `stamp`, a file naming the build, changes while neither is in place,
 * so that a run stopped at any point never leaves one build under another's name.
 */
export function putInPlace(made, place, stamp, rename = renameSync) {
  const old = `${place}.old`;
  rmSync(old, { recursive: true, force: true });
  const named = stamp && existsSync(stamp.path) ? readFileSync(stamp.path) : null;
  if (existsSync(place)) rename(place, old);
  try {
    if (stamp) {
      writeFileSync(`${stamp.path}.tmp`, stamp.text);
      rename(`${stamp.path}.tmp`, stamp.path);
    }
    rename(made, place);
  } catch (error) {
    if (stamp) {
      rmSync(`${stamp.path}.tmp`, { force: true });
      if (named) writeFileSync(stamp.path, named);
      else rmSync(stamp.path, { force: true });
    }
    if (existsSync(old)) rename(old, place);
    throw error;
  }
  try {
    rmSync(old, { recursive: true, force: true });
  } catch (error) {
    console.warn(`The new build is staged; its predecessor could not be removed from ${old} (${error.code}). The next run tries again.`);
  }
}
