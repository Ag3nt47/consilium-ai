// Checks GitHub Releases for a newer Consilium every 30 minutes, or every 5 minutes while main
// carries a version whose release is still being built (see update-schedule.mjs), or when asked. A newer release's
// installer is downloaded in the background and checked against GitHub's published SHA-256. The
// existing automatic installer applies it when enabled; Update Now remains available otherwise.
// Only the public releases API is contacted, with no identifying data.
import { getVersion } from "@tauri-apps/api/app";
import { OS } from "./platform";
import { api } from "./api";
import { checkInterval, nextCheckDelay, recordExpected } from "./update-schedule.mjs";

export const REPO = "Ag3nt47/consilium-ai";
export const RELEASES_URL = `https://github.com/${REPO}/releases`;
const RELEASE_METADATA_TIMEOUT_MS = 15_000;
const KEY = "consilium.updates";

export interface UpdateInfo {
  current: string;
  latest: string;
  url: string;
  notes: string;
  publishedAt: string;
  /** True when the newer version is on GitHub's main branch but has no published installer yet. */
  unreleased?: boolean;
}

interface Cache {
  lastCheck: number;
  etag?: string;
  latest?: Omit<UpdateInfo, "current">;
  /** The installer for this computer, retained so a failed or interrupted staging can retry. */
  asset?: ReleaseAsset;
  /** A version on main newer than the latest release and this build: its release is expected. */
  expected?: string;
  /** Written by earlier builds; always cleared now. */
  expectedSince?: number;
}

interface ReleaseAsset {
  name: string;
  url: string;
  digest: string;
}

/** What a check reports while it runs, for the update emblem. */
export interface UpdateCheckHooks {
  /** GitHub is being asked for the newest release (true), and when that is over (false). */
  onChecking?: (active: boolean) => void;
  onDownloadStart?: (version: string) => void;
  /** The download `onDownloadStart` announced is over, whether or not it worked. */
  onDownloadEnd?: (version: string) => void;
  onDownloadFailure?: (error: unknown) => void;
}

let stagingVersion: string | null = null;
let queuedStage: { version: string; start: () => void } | null = null;

function readCache(): Cache {
  try {
    return JSON.parse(localStorage.getItem(KEY) || "") as Cache;
  } catch {
    return { lastCheck: 0 };
  }
}

/** The version on main whose release is still being built, if the last check found one. */
export function expectedRelease(): string | null {
  return readCache().expected || null;
}

export function nextUpdateCheckDelay(): number {
  return nextCheckDelay(readCache());
}

function writeCache(c: Cache) {
  try {
    localStorage.setItem(KEY, JSON.stringify(c));
  } catch {
    /* storage unavailable: just check again next time */
  }
}

/** Compares dotted versions like "1.2.10" and "v1.3.0". Returns >0 when a is newer. */
export function compareVersions(a: string, b: string): number {
  const parse = (v: string) => v.replace(/^v/i, "").split(/[.+-]/).slice(0, 3).map((n) => parseInt(n, 10) || 0);
  const [x, y] = [parse(a), parse(b)];
  for (let i = 0; i < 3; i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) - (y[i] ?? 0);
  return 0;
}

function releaseAsset(assets: unknown[], linuxPackage: string | null): ReleaseAsset | undefined {
  const candidates = assets
    .filter((a): a is Record<string, unknown> => !!a && typeof a === "object")
    .map((a) => ({
      name: String(a.name || ""),
      url: typeof a.browser_download_url === "string" ? a.browser_download_url : "",
      digest: typeof a.digest === "string" ? a.digest : "",
    }))
    .filter((a) => a.url && a.digest);
  const matches = (a: ReleaseAsset) => {
    const name = a.name.toLowerCase();
    if (OS === "mac") return name.endsWith(".dmg");
    if (OS === "windows") return name.endsWith("-setup.exe");
    if (OS === "linux") return name.endsWith(linuxPackage ? `.${linuxPackage}` : ".appimage");
    return false;
  };
  const matching = candidates.filter(matches);
  if (OS === "mac") {
    return matching.find((a) => a.name.toLowerCase() === "consilium-macos.dmg") ?? matching[0];
  }
  return matching[0];
}

/** Stages a release asset once and retains a newer release found during an active download. */
function stageRelease(
  current: string,
  latest: Omit<UpdateInfo, "current"> | undefined,
  asset: ReleaseAsset | undefined,
  hooks: UpdateCheckHooks,
) {
  if (!latest || !asset || compareVersions(latest.latest, current) <= 0) return;
  const version = latest.latest;
  const start = () => {
    stagingVersion = version;
    let announced = false;
    void (async () => {
      const already = await api.updateAvailable().catch(() => null);
      if (already && compareVersions(already.version, version) >= 0) return;
      announced = true;
      hooks.onDownloadStart?.(version);
      await api.stageReleaseUpdate(version, asset.url, asset.digest);
    })()
      .catch((error: unknown) => { hooks.onDownloadFailure?.(error); })
      .finally(() => {
        if (announced) hooks.onDownloadEnd?.(version);
        stagingVersion = null;
        const next = queuedStage;
        queuedStage = null;
        next?.start();
      });
  };
  if (stagingVersion) {
    if (compareVersions(version, stagingVersion) > 0 &&
      (!queuedStage || compareVersions(version, queuedStage.version) > 0)) {
      queuedStage = { version, start };
    }
    return;
  }
  start();
}

/** Returns update details when a newer release exists, otherwise null. */
export async function checkForUpdate(force = false, hooks: UpdateCheckHooks = {}): Promise<UpdateInfo | null> {
  const current = await getVersion();
  const cache = readCache();
  const age = Date.now() - cache.lastCheck;
  const fresh = age >= 0 && age < checkInterval(cache);
  if (!force && fresh) {
    stageRelease(current, cache.latest, cache.asset, hooks);
    return cache.latest && compareVersions(cache.latest.latest, current) > 0 ? { current, ...cache.latest } : null;
  }
  hooks.onChecking?.(true);
  try {
    return await askGitHub(force, current, cache, hooks);
  } finally {
    hooks.onChecking?.(false);
  }
}

/** Asks GitHub for the newest release, starts its download when it is newer, and reports it. */
async function askGitHub(force: boolean, current: string, cache: Cache, hooks: UpdateCheckHooks): Promise<UpdateInfo | null> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), RELEASE_METADATA_TIMEOUT_MS);
  try {
    const headers: Record<string, string> = { Accept: "application/vnd.github+json" };
    // Old caches lack the installer metadata. Fetch the full release once to fill it rather than
    // accepting a 304 that would leave this computer unable to stage the known update.
    if (cache.etag && cache.latest && cache.asset) headers["If-None-Match"] = cache.etag;
    const res = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, { headers, signal: controller.signal });
    if (res.status === 304 && cache.latest) {
      writeCache({ ...cache, lastCheck: Date.now() });
    } else if (res.ok) {
      const r = await res.json();
      const latest = {
        latest: String(r.tag_name || ""),
        url: typeof r.html_url === "string" && r.html_url.startsWith(`https://github.com/${REPO}/`) ? r.html_url : RELEASES_URL,
        notes: String(r.body || "").slice(0, 4000),
        publishedAt: String(r.published_at || ""),
      };
      const pkg = OS === "linux" ? await api.linuxPackageKind().catch(() => null) : null;
      const asset = Array.isArray(r.assets) ? releaseAsset(r.assets, pkg) : undefined;
      writeCache({ ...cache, lastCheck: Date.now(), etag: res.headers.get("ETag") || undefined, latest, asset });
    } else {
      // Keep rate-limit and missing-release checks on schedule. Retry server failures on reconnect.
      if (res.status < 500) writeCache({ ...cache, lastCheck: Date.now() });
      if (force) throw new Error(`GitHub returned HTTP ${res.status}`);
    }
  } catch (error) {
    if (force) throw error;
    // A cached installer can still be reachable when release metadata is unavailable.
  } finally {
    clearTimeout(timer);
  }
  const c = readCache();
  stageRelease(current, c.latest, c.asset, hooks);
  if (c.latest && compareVersions(c.latest.latest, current) > 0) {
    if (c.expected) writeCache({ ...c, ...recordExpected(undefined) });
    return { current, ...c.latest };
  }
  // Releases lag behind the source while the release build runs. A newer version on main means an
  // installer is expected soon, so checks speed up until it is published; a manual check also
  // reports it, marked unreleased, so "up to date" is never claimed while GitHub has something newer.
  const main = await mainVersion();
  const pending = main && compareVersions(main, current) > 0 &&
    (!c.latest || compareVersions(main, c.latest.latest) > 0) ? main : undefined;
  if (main !== null) writeCache({ ...readCache(), ...recordExpected(pending) });
  if (!force || !pending) return null;
  return { current, latest: pending, url: `https://github.com/${REPO}`, notes: "", publishedAt: "", unreleased: true };
}

/** The version in main's package.json, or null when GitHub can't be read. */
async function mainVersion(): Promise<string | null> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), RELEASE_METADATA_TIMEOUT_MS);
  try {
    const res = await fetch(`https://api.github.com/repos/${REPO}/contents/package.json?ref=main`, {
      headers: { Accept: "application/vnd.github.raw+json" },
      signal: controller.signal,
    });
    if (!res.ok) return null;
    return String((await res.json()).version || "");
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}
