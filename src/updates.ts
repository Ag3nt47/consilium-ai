// Checks GitHub Releases for a newer Consilium every 30 minutes, or every 5 minutes while main
// carries a version whose release is still being built (see update-schedule.mjs), or when asked. A newer release's
// installer is downloaded in the background and checked against GitHub's published SHA-256. The
// existing automatic installer applies it when enabled; Update Now remains available otherwise.
// Checks stay off until this profile explicitly selects a verified repository.
import { getVersion } from "@tauri-apps/api/app";
import { OS } from "./platform";
import { api } from "./api";
import { checkInterval, nextCheckDelay, rateLimitRemaining, rateLimitUntil, recordExpected } from "./update-schedule.mjs";
import { validRepository } from "./update-repository.mjs";

export let RELEASES_URL = "";
const RELEASE_METADATA_TIMEOUT_MS = 15_000;

interface Source {
  repo: string;
  releases: string;
  key: string;
  requests: Set<AbortController>;
  memory?: { cache: Cache; unsaved: boolean };
  check?: { force: boolean; promise: Promise<UpdateInfo | null>; finish: () => void };
}

let source: Source | null = null;

/** The native per-user setting is authoritative. Never infer a source from old release caches. */
export function setUpdateRepository(repo: string | null): void {
  const next = validRepository(repo) ? repo : null;
  if (next === getUpdateRepository()) return;
  const old = source;
  RELEASES_URL = next ? `https://github.com/${next}/releases` : "";
  source = next ? {
    repo: next, releases: RELEASES_URL, key: `consilium.updates.v2.${OS}.${next.toLowerCase()}`, requests: new Set(),
  } : null;
  queuedStage = null;
  old?.check?.finish();
  for (const controller of old?.requests ?? []) controller.abort();
  staging?.finish();
}

export function getUpdateRepository(): string | null {
  return source?.repo ?? null;
}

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
  retryNotBefore?: number;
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

let staging: { source: Source; version: string; finish: () => void } | null = null;
let queuedStage: { version: string; start: () => void } | null = null;

const validVersion = (value: unknown): value is string =>
  typeof value === "string" && /^[vV]?\d{1,10}\.\d{1,10}\.\d{1,10}$/.test(value);

// Compare only plain GitHub paths. Encoded separators, redirects, lookalike hosts,
// query parameters and dot segments must never choose a different download.
function releasePath(s: Source, value: unknown, suffix: string): boolean {
  return typeof value === "string" && /^[\x21-\x7e]+$/.test(value)
    && value.slice(0, s.releases.length).toLowerCase() === s.releases.toLowerCase()
    && value.slice(s.releases.length) === suffix;
}

function releaseLink(s: Source, value: unknown, version: string): string {
  const suffix = `/tag/${version}`;
  return releasePath(s, value, suffix) ? s.releases + suffix : s.releases;
}

function validAsset(s: Source, version: string, asset: ReleaseAsset, linuxPackage?: string | null): boolean {
  const name = typeof asset?.name === "string" ? asset.name.toLowerCase() : "";
  if (OS === "mac" && !name.endsWith(".dmg")) return false;
  if (OS === "windows" && !name.endsWith("-setup.exe")) return false;
  if (OS === "linux" && (linuxPackage === undefined ? !/\.(?:appimage|deb|rpm)$/.test(name)
    : !name.endsWith(linuxPackage ? `.${linuxPackage}` : ".appimage"))) return false;
  return typeof asset?.name === "string" && /^[A-Za-z0-9][A-Za-z0-9._+-]{0,254}$/.test(asset.name)
    && !asset.name.includes("..") && typeof asset.digest === "string" && /^sha256:[a-fA-F0-9]{64}$/.test(asset.digest)
    && releasePath(s, asset.url, `/download/${version}/${asset.name}`);
}

function parseCache(s: Source, text: string): Cache {
  const empty: Cache = { lastCheck: 0 };
  if (!text) return empty;
  try {
    const cache = JSON.parse(text) as Cache;
    if (!Number.isSafeInteger(cache?.lastCheck)) return empty;
    const result: Cache = { lastCheck: cache.lastCheck };
    if (rateLimitRemaining(cache)) result.retryNotBefore = cache.retryNotBefore;
    if (validVersion(cache.expected)) result.expected = cache.expected;
    const latest = cache.latest;
    if (latest) {
      if (!validVersion(latest.latest) || typeof latest.notes !== "string" || typeof latest.publishedAt !== "string") return empty;
      if (!releasePath(s, latest.url, "") && !releasePath(s, latest.url, `/tag/${latest.latest}`)) return empty;
      result.latest = { latest: latest.latest, url: releaseLink(s, latest.url, latest.latest),
        notes: latest.notes.slice(0, 4000), publishedAt: latest.publishedAt };
      if (cache.asset && !validAsset(s, latest.latest, cache.asset)) return empty;
      result.asset = cache.asset;
      if (typeof cache.etag === "string" && /^[\x20-\x7e]{1,256}$/.test(cache.etag)) result.etag = cache.etag;
    }
    return result;
  } catch {
    return empty;
  }
}

function readCache(s: Source | null): Cache {
  if (!s) return { lastCheck: 0 };
  const memory = s.memory;
  try {
    const stored = parseCache(s, localStorage.getItem(s.key) || "");
    if (!memory) return stored;
    // A failed write leaves the old value readable. Prefer our newer result,
    // but still honor a longer valid cooldown recorded by another window.
    const now = Date.now();
    const storedWait = rateLimitRemaining(stored, now);
    if (rateLimitRemaining(memory.cache, now) > storedWait || (memory.unsaved && !storedWait)) return memory.cache;
    return stored;
  } catch {
    return memory?.cache ?? { lastCheck: 0 };
  }
}

/** The version on main whose release is still being built, if the last check found one. */
export function expectedRelease(): string | null {
  return readCache(source).expected || null;
}

export function nextUpdateCheckDelay(): number {
  return nextCheckDelay(readCache(source));
}

function writeCache(s: Source, c: Cache) {
  if (s !== source) return;
  // The fallback belongs to this verified source only and passes through the
  // same version, installer URL, digest and ETag validation as disk metadata.
  const text = JSON.stringify(c);
  const cache = parseCache(s, text);
  try {
    localStorage.setItem(s.key, text);
    s.memory = { cache, unsaved: false };
  } catch {
    s.memory = { cache, unsaved: true };
  }
}

/** Compares dotted versions like "1.2.10" and "v1.3.0". Returns >0 when a is newer. */
export function compareVersions(a: string, b: string): number {
  const parse = (v: string) => v.replace(/^v/i, "").split(/[.+-]/).slice(0, 3).map((n) => parseInt(n, 10) || 0);
  const [x, y] = [parse(a), parse(b)];
  for (let i = 0; i < 3; i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) - (y[i] ?? 0);
  return 0;
}

function releaseAsset(s: Source, version: string, assets: unknown[], linuxPackage: string | null): ReleaseAsset | undefined {
  const matching = assets
    .filter((a): a is Record<string, unknown> => !!a && typeof a === "object")
    .map((a) => ({
      name: typeof a.name === "string" ? a.name : "",
      url: typeof a.browser_download_url === "string" ? a.browser_download_url : "",
      digest: typeof a.digest === "string" ? a.digest : "",
    }))
    .filter((a) => validAsset(s, version, a, linuxPackage));
  if (OS === "mac") {
    return matching.find((a) => a.name.toLowerCase() === "consilium-macos.dmg") ?? matching[0];
  }
  return matching[0];
}

// The release cache belongs to a repository and OS. Linux installations can
// share that profile, but only the running package type can reuse the asset.
function cachedInstaller(s: Source, cache: Cache, linuxPackage: string | null): ReleaseAsset | undefined {
  const { latest, asset } = cache;
  return latest && asset && validAsset(s, latest.latest, asset, linuxPackage) ? asset : undefined;
}

/** Stages a release asset once and retains a newer release found during an active download. */
function stageRelease(
  s: Source,
  current: string,
  cache: Cache,
  linuxPackage: string | null,
  hooks: UpdateCheckHooks,
) {
  const latest = cache.latest;
  const asset = cachedInstaller(s, cache, linuxPackage);
  if (s !== source || !latest || !asset || compareVersions(latest.latest, current) <= 0) return;
  const version = latest.latest;
  const start = () => {
    if (s !== source) return;
    let announced = false;
    const finish = () => {
      if (!announced) return;
      announced = false;
      hooks.onDownloadEnd?.(version);
    };
    staging = { source: s, version, finish };
    void (async () => {
      const already = await api.updateAvailable().catch(() => null);
      if (s !== source || (already && compareVersions(already.version, version) >= 0)) return;
      announced = true;
      hooks.onDownloadStart?.(version);
      if (s === source) await api.stageReleaseUpdate(version, asset.url, asset.digest);
    })()
      .catch((error: unknown) => { if (s === source) hooks.onDownloadFailure?.(error); })
      .finally(() => {
        finish();
        staging = null;
        const next = queuedStage;
        queuedStage = null;
        next?.start();
      });
  };
  if (staging) {
    if ((staging.source !== s || compareVersions(version, staging.version) > 0) &&
      (!queuedStage || compareVersions(version, queuedStage.version) > 0)) {
      queuedStage = { version, start };
    }
    return;
  }
  start();
}

/** Returns update details when a newer release exists, otherwise null. */
export async function checkForUpdate(force = false, hooks: UpdateCheckHooks = {}, onStartup = false): Promise<UpdateInfo | null> {
  const s = source;
  if (!s) return null;
  const current = await getVersion();
  if (s !== source) return null;
  // gh can switch accounts independently of the app. Even a fresh cache may
  // contain an installer, so verify ownership before reading or staging it.
  const verified = await api.getUpdateRepository().catch(() => null);
  if (s !== source) return null;
  if (verified !== s.repo) {
    if (force) throw new Error("Could not verify your update repository. Check the signed-in GitHub account in Settings → Updates.");
    return null;
  }
  // Only an explicit null identifies a portable Linux install. An IPC failure
  // cannot authorize an AppImage download or a retry from a previous install.
  const pkg = OS === "linux" ? await api.linuxPackageKind().catch(() => undefined) : null;
  if (s !== source) return null;
  if (pkg !== null && pkg !== "deb" && pkg !== "rpm") {
    if (force) throw new Error("Could not determine the Linux package type. Try again later.");
    return null;
  }
  // A scheduled check, a peer request and a manual check can overlap. Only one
  // network check may write this repository's metadata at a time. Calls with the
  // same error/reporting policy share it. A manual check that followed an automatic
  // one still reports an unpublished version or a GitHub error explicitly.
  while (s.check) {
    const pending = s.check;
    if (pending.force === force) return pending.promise;
    await pending.promise.catch(() => null);
    if (s !== source) return null;
    const stillVerified = await api.getUpdateRepository().catch(() => null);
    if (s !== source) return null;
    if (stillVerified !== s.repo) {
      if (force) throw new Error("Could not verify your update repository. Check the signed-in GitHub account in Settings → Updates.");
      return null;
    }
  }
  const cache = readCache(s);
  const cooldown = rateLimitRemaining(cache);
  const age = Date.now() - cache.lastCheck;
  const fresh = age >= 0 && age < checkInterval(cache) && (!cache.asset || !!cachedInstaller(s, cache, pkg));
  if (cooldown || (!force && !onStartup && fresh)) {
    if (force) throw rateLimitError(cooldown);
    stageRelease(s, current, cache, pkg, hooks);
    return cache.latest && compareVersions(cache.latest.latest, current) > 0 ? { current, ...cache.latest } : null;
  }
  // Publish the shared promise before running callbacks (which can synchronously
  // trigger another check). A source change isolates old callers and aborts fetches.
  let announced = false;
  const finish = () => {
    if (!announced) return;
    announced = false;
    hooks.onChecking?.(false);
  };
  const promise = Promise.resolve().then(async () => {
    if (s !== source) return null;
    announced = true;
    hooks.onChecking?.(true);
    try {
      const result = await askGitHub(s, force, current, pkg, cache, hooks);
      return s === source ? result : null;
    } finally {
      finish();
    }
  }).finally(() => {
    if (s.check?.promise === promise) s.check = undefined;
  });
  s.check = { force, promise, finish };
  return promise;
}

function rateLimitError(wait: number): Error {
  return new Error(`GitHub has limited update checks. Try again in about ${Math.max(1, Math.ceil(wait / 60_000))} minute(s).`);
}

function rateLimitResponse(s: Source, res: Response): number | undefined {
  const now = Date.now();
  const retryNotBefore = rateLimitUntil(res.status, res.headers, now);
  if (retryNotBefore !== undefined) {
    writeCache(s, { ...readCache(s), lastCheck: now, retryNotBefore });
  }
  return retryNotBefore;
}

/** Asks GitHub for the newest release, starts its download when it is newer, and reports it. */
async function askGitHub(s: Source, force: boolean, current: string, pkg: string | null, cache: Cache, hooks: UpdateCheckHooks): Promise<UpdateInfo | null> {
  if (s !== source) return null;
  const controller = new AbortController();
  s.requests.add(controller);
  const timer = setTimeout(() => controller.abort(), RELEASE_METADATA_TIMEOUT_MS);
  try {
    const headers: Record<string, string> = { Accept: "application/vnd.github+json" };
    // A 304 cannot provide the right installer after changing Linux package type.
    if (cache.etag && cachedInstaller(s, cache, pkg)) headers["If-None-Match"] = cache.etag;
    const res = await fetch(`https://api.github.com/repos/${s.repo}/releases/latest`, {
      headers, signal: controller.signal, redirect: "error", credentials: "omit", referrerPolicy: "no-referrer", cache: "no-store",
    });
    if (s !== source) return null;
    const limitedUntil = rateLimitResponse(s, res);
    if (limitedUntil !== undefined) {
      if (force) throw rateLimitError(limitedUntil - Date.now());
      // The current cached installer is still bound to the verified source.
      // Do not spend another request on package.json during the cooldown.
      stageRelease(s, current, cache, pkg, hooks);
      return cache.latest && compareVersions(cache.latest.latest, current) > 0 ? { current, ...cache.latest } : null;
    }
    if (res.status === 304 && headers["If-None-Match"]) {
      writeCache(s, { ...cache, lastCheck: Date.now(), retryNotBefore: undefined });
    } else if (res.ok) {
      const r = await res.json();
      if (s !== source) return null;
      if (!validVersion(r?.tag_name)) throw new Error("GitHub did not return a supported release version.");
      const latest = {
        latest: r.tag_name,
        url: releaseLink(s, r.html_url, r.tag_name),
        notes: String(r.body || "").slice(0, 4000),
        publishedAt: String(r.published_at || ""),
      };
      const asset = Array.isArray(r.assets) ? releaseAsset(s, latest.latest, r.assets, pkg) : undefined;
      writeCache(s, { ...cache, lastCheck: Date.now(), retryNotBefore: undefined, etag: res.headers.get("ETag") || undefined, latest, asset });
    } else {
      // Keep rate-limit and missing-release checks on schedule. Retry server failures on reconnect.
      if (res.status < 500) writeCache(s, { ...cache, lastCheck: Date.now() });
      if (force) throw new Error(`GitHub returned HTTP ${res.status}`);
    }
  } catch (error) {
    if (s === source && force) throw error;
    // A cached installer can still be reachable when release metadata is unavailable.
  } finally {
    clearTimeout(timer);
    s.requests.delete(controller);
  }
  if (s !== source) return null;
  const c = readCache(s);
  stageRelease(s, current, c, pkg, hooks);
  if (c.latest && compareVersions(c.latest.latest, current) > 0) {
    // An intermediate release must not turn off the fast polling for the
    // newer version still being built on main.  Clear the expectation only
    // after the published release reaches or passes that version.
    if (c.expected && compareVersions(c.latest.latest, c.expected) >= 0) {
      writeCache(s, { ...c, ...recordExpected(undefined) });
    }
    return { current, ...c.latest };
  }
  // Releases lag behind the source while the release build runs. A newer version on main means an
  // installer is expected soon, so checks speed up until it is published; a manual check also
  // reports it, marked unreleased, so "up to date" is never claimed while GitHub has something newer.
  const main = await mainVersion(s);
  if (s !== source) return null;
  const mainCooldown = rateLimitRemaining(readCache(s));
  if (mainCooldown && force) throw rateLimitError(mainCooldown);
  if (main === null) {
    // Settings treats a null result as "up to date". Keep any previous expectation
    // until we can verify the source version again.
    if (force) throw new Error("Could not verify the version in package.json on main. Try again later.");
    return null;
  }
  const pending = compareVersions(main, current) > 0 &&
    (!c.latest || compareVersions(main, c.latest.latest) > 0) ? main : undefined;
  writeCache(s, { ...readCache(s), ...recordExpected(pending) });
  if (!force || !pending) return null;
  return { current, latest: pending, url: s.releases, notes: "", publishedAt: "", unreleased: true };
}

/** The version in main's package.json, or null when GitHub can't be read. */
async function mainVersion(s: Source): Promise<string | null> {
  if (s !== source) return null;
  const controller = new AbortController();
  s.requests.add(controller);
  const timer = setTimeout(() => controller.abort(), RELEASE_METADATA_TIMEOUT_MS);
  try {
    const res = await fetch(`https://api.github.com/repos/${s.repo}/contents/package.json?ref=main`, {
      headers: { Accept: "application/vnd.github.raw+json" },
      signal: controller.signal, redirect: "error", credentials: "omit", referrerPolicy: "no-referrer", cache: "no-store",
    });
    if (s !== source || rateLimitResponse(s, res) !== undefined || !res.ok) return null;
    const version = (await res.json()).version;
    return s === source && validVersion(version) ? version : null;
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
    s.requests.delete(controller);
  }
}
