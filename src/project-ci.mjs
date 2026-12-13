// Status dots for the update menu's project chooser: one GitHub-checks light per published
// project, read in one batch per folder level and kept for two minutes.

const WORD = { pass: "passing", fail: "failing", running: "running", none: "no checks", error: "unknown" };

/** Tooltip for a project's dot. */
export function ciDotTitle(s) {
  const head = `GitHub checks ${WORD[s.state] ?? "unknown"} on ${s.branch}${s.commit ? ` @${s.commit}` : ""}`;
  if (s.state === "fail" && s.failed.length) return `${head}\nFailed: ${s.failed.join(", ")}${s.url ? "\nClick the dot to open the run." : ""}`;
  if (s.detail) return `${head}\n${s.detail}`;
  return s.url ? `${head}\nClick the dot to open the run.` : head;
}

export const CI_DOT_TTL = 120_000;

/**
 * Batches lookups: asks `fetcher(paths)` only for paths with no fresh answer, and shares one
 * request among callers asking at the same time.
 */
export function makeCiDots(fetcher, now = () => Date.now()) {
  const known = new Map(); // path → { at, status | null }
  const pending = new Map(); // path → Promise
  return async function lookup(paths) {
    const t = now();
    const want = paths.filter((p) => !pending.has(p) && !(known.has(p) && t - known.get(p).at < CI_DOT_TTL));
    if (want.length) {
      const req = fetcher(want).then(
        (list) => {
          const at = now();
          for (const p of want) known.set(p, { at, status: null });
          for (const s of list) if (want.includes(s.path)) known.set(s.path, { at, status: s });
        },
        () => undefined,
      ).finally(() => want.forEach((p) => pending.delete(p)));
      for (const p of want) pending.set(p, req);
    }
    await Promise.all(paths.map((p) => pending.get(p)).filter(Boolean));
    const out = new Map();
    for (const p of paths) {
      const k = known.get(p);
      if (k?.status) out.set(p, k.status);
    }
    return out;
  };
}

/**
 * One batched lookup per workspace root, so switching to a conversation in another workspace
 * asks the backend with that workspace's root rather than the first one ever used.
 */
export function makeWorkspaceCiDots(fetcher, now = () => Date.now()) {
  const byRoot = new Map();
  function lookup(workspace, paths) {
    let one = byRoot.get(workspace);
    if (!one) {
      one = makeCiDots((want) => fetcher(workspace, want), now);
      byRoot.set(workspace, one);
    }
    return one(paths);
  }
  /** Drops every kept answer, so the next lookup asks GitHub again (the menu was reopened). */
  lookup.clear = () => byRoot.clear();
  return lookup;
}
