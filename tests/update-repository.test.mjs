import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";
import { validRepository } from "../src/update-repository.mjs";
import * as schedule from "../src/update-schedule.mjs";

const alpha = "First-User/My_App.2";
const beta = "Other/Project";
const invalid = [null, undefined, false, 1, "", "owner", "owner/", "/repo", "a/b/c", "a/b/", "a/.", "a/..",
  "a/b.Git", "a/.git", "a/b?x", "a/b#x", "a\\b/c", "a/b%2Fc", "a/b\n", " a/b", "a/b ", "https://github.com/a/b",
  "x_y/b", "-a/b", "a-/b", "a--b/c", "é/b", "x/名", "x".repeat(40) + "/b", "a/" + "x".repeat(101)];

test("only canonical GitHub repository names are accepted", () => {
  for (const value of [alpha, beta, "a/b", "a/.github", "x".repeat(39) + "/" + "y".repeat(100)]) {
    assert.equal(validRepository(value), true, value);
  }
  for (const value of invalid) assert.equal(validRepository(value), false, JSON.stringify(value));
});

// The dependency-free privacy job still checks repository validation.
let ts;
try { ts = (await import("typescript-ast")).default; }
catch (e) { if (e.code !== "ERR_MODULE_NOT_FOUND") throw e; }
const options = { skip: !ts && "UI checks run with frontend dependencies installed" };
const code = ts?.transpileModule(readFileSync(new URL("../src/updates.ts", import.meta.url), "utf8"), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText;
const tick = () => new Promise(setImmediate);
const digest = "sha256:" + "ab".repeat(32);
const releaseUrl = repo => `https://github.com/${repo}/releases`;
const asset = (repo, version = "v2.0.0", name = "Consilium-Windows-Setup.exe") => ({
  name, digest, browser_download_url: `${releaseUrl(repo)}/download/${version}/${name}`,
});
const release = (repo, tag_name = "v2.0.0") => ({
  tag_name, html_url: `${releaseUrl(repo)}/tag/${tag_name}`, assets: [asset(repo, tag_name)],
});
const reply = (data, etag, status = 200) => ({
  status, ok: status === 200, headers: { get: () => etag }, json: async () => data,
});
function deferred() {
  let resolve, reject;
  const promise = new Promise((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

function fixture(os = "windows", unavailable = false) {
  const exports = {}, requests = [], responses = [], downloads = [], store = new Map();
  const api = {
    getUpdateRepository: async () => exports.getUpdateRepository(),
    updateAvailable: async () => null, linuxPackageKind: async () => null,
    stageReleaseUpdate: async (...args) => { downloads.push(args); },
  };
  const modules = {
    "./api": { api }, "./platform": { OS: os }, "@tauri-apps/api/app": { getVersion: async () => "1.0.0" },
    "./update-schedule.mjs": schedule, "./update-repository.mjs": { validRepository },
  };
  vm.runInNewContext(code, {
    exports, require: name => modules[name], AbortController, setTimeout, clearTimeout,
    localStorage: { getItem: key => store.get(key), setItem: (key, value) => {
      if (unavailable) throw new Error("Storage unavailable");
      store.set(key, value);
    } },
    fetch: async (url, init) => {
      requests.push({ url, ...init });
      assert.ok(responses.length, "unexpected GitHub request");
      return responses.shift();
    },
  });
  return { u: exports, requests, responses, downloads, store, api };
}

test("unset or invalid configuration makes no requests and ignores the legacy global cache", options, async () => {
  const { u, requests, store, downloads, api } = fixture();
  let verifications = 0;
  api.getUpdateRepository = async () => { verifications++; return null; };
  store.set("consilium.updates", JSON.stringify({ lastCheck: Date.now(), expected: "9.0.0", latest: release(alpha) }));
  assert.equal(u.RELEASES_URL, "");
  for (const value of invalid) {
    u.setUpdateRepository(alpha);
    u.setUpdateRepository(value);
    assert.equal(u.getUpdateRepository(), null);
    assert.equal(u.RELEASES_URL, "");
    assert.equal(u.expectedRelease(), null);
    assert.equal(await u.checkForUpdate(true), null);
    assert.equal(await u.checkForUpdate(false, {}, true), null);
  }
  assert.deepEqual(requests, []);
  assert.deepEqual(downloads, []);
  assert.equal(store.size, 1);
  assert.equal(verifications, 0);
});

test("a switched or unverifiable GitHub account cannot use a cached installer or query the old repository", options, async () => {
  const { u, requests, responses, downloads, api } = fixture();
  u.setUpdateRepository(alpha);
  responses.push(reply(release(alpha)));
  await u.checkForUpdate();
  await tick();
  assert.equal(downloads.length, 1);
  for (const verify of [async () => beta, async () => null, async () => { throw new Error("signed out"); }]) {
    api.getUpdateRepository = verify;
    assert.equal(await u.checkForUpdate(), null);
    assert.equal(await u.checkForUpdate(false, {}, true), null);
    await assert.rejects(u.checkForUpdate(true), /verify your update repository/);
    await tick();
    assert.equal(requests.length, 1);
    assert.equal(downloads.length, 1);
  }
  api.getUpdateRepository = async () => alpha;
  assert.equal((await u.checkForUpdate()).latest, "v2.0.0");
  assert.equal(requests.length, 1);
});

test("an ownership reply from before a disconnect or source change cannot authorize a check", options, async () => {
  const { u, requests, downloads, api } = fixture();
  for (const next of [null, beta, alpha]) {
    const late = deferred();
    api.getUpdateRepository = () => late.promise;
    u.setUpdateRepository(alpha);
    const check = u.checkForUpdate(true);
    await tick();
    u.setUpdateRepository(null);
    u.setUpdateRepository(next);
    late.resolve(alpha);
    assert.equal(await check, null);
  }
  assert.deepEqual(requests, []);
  assert.deepEqual(downloads, []);
});

test("the configured repo owns links, checksums, conditional requests, and forced startup checks", options, async () => {
  const { u, requests, responses, downloads, store } = fixture();
  u.setUpdateRepository(alpha);
  assert.equal(u.RELEASES_URL, releaseUrl(alpha));
  responses.push(reply(release(alpha.toLowerCase()), '"first"'));
  assert.equal((await u.checkForUpdate()).url, releaseUrl(alpha) + "/tag/v2.0.0");
  await tick();
  assert.deepEqual(downloads[0], ["v2.0.0", asset(alpha.toLowerCase()).browser_download_url, digest]);
  await u.checkForUpdate();
  assert.equal(requests.length, 1);
  responses.push(reply(null, null, 304));
  await u.checkForUpdate(false, {}, true);
  assert.equal(requests[1].headers["If-None-Match"], '"first"');
  u.setUpdateRepository(beta);
  responses.push(reply(release(beta, "v3.0.0"), '"second"'));
  assert.equal((await u.checkForUpdate()).latest, "v3.0.0");
  assert.equal(requests[2].headers["If-None-Match"], undefined);
  assert.equal(requests[2].url, `https://api.github.com/repos/${beta}/releases/latest`);
  assert.equal(store.size, 2);
  u.setUpdateRepository(alpha);
  assert.equal((await u.checkForUpdate()).latest, "v2.0.0");
  assert.equal(requests.length, 3);
  for (const req of requests) {
    assert.equal(req.redirect, "error");
    assert.equal(req.credentials, "omit");
    assert.equal(req.referrerPolicy, "no-referrer");
    assert.equal(req.cache, "no-store");
  }
});

test("release links, assets, and cached URLs cannot escape the selected repository", options, async () => {
  const { u, responses, requests, downloads, store } = fixture();
  u.setUpdateRepository(alpha);
  const good = asset(alpha);
  const bad = [asset(beta), asset(alpha, "v8.0.0"), asset(alpha, undefined, "other.txt"),
    { ...good, digest: "sha256:bad" }, { ...good, name: "other-setup.exe" },
    ...["?redir", "#frag", "/extra", "/../file"].map(s => ({ ...good, browser_download_url: good.browser_download_url + s })),
    { ...good, browser_download_url: good.browser_download_url.replace("github.com/", "github.com.evil/") },
    { ...good, browser_download_url: good.browser_download_url.replace("/download/", "/download/%2e%2e/") }];
  responses.push(reply({ ...release(beta), assets: bad }, '"unsafe"'));
  assert.equal((await u.checkForUpdate(true)).url, releaseUrl(alpha));
  await tick();
  assert.equal(downloads.length, 0);
  const [key, text] = [...store][0];
  const cache = JSON.parse(text);
  cache.asset = { ...good, url: asset(beta).browser_download_url };
  store.set(key, JSON.stringify(cache));
  responses.push(reply(release(alpha)));
  await u.checkForUpdate();
  assert.equal(requests.length, 2);
  assert.equal(requests[1].headers["If-None-Match"], undefined);
  await tick();
  assert.deepEqual(downloads, [["v2.0.0", good.browser_download_url, digest]]);
});

test("switching away and back rejects a late metadata response, including its ETag", options, async () => {
  const { u, responses, requests, downloads, store } = fixture();
  const late = deferred();
  responses.push(late.promise);
  u.setUpdateRepository(alpha);
  const result = u.checkForUpdate(true);
  await tick();
  u.setUpdateRepository(beta);
  assert.equal(requests[0].signal.aborted, true);
  u.setUpdateRepository(alpha);
  late.resolve(reply(release(alpha), '"stale"'));
  assert.equal(await result, null);
  assert.equal(store.size, 0);
  assert.deepEqual(downloads, []);
});

test("installer selection honors the local package type and ignores assets for other repositories", options, async () => {
  const names = ["Consilium-Windows-Setup.exe", "legacy.dmg", "Consilium-macOS.dmg",
    "Consilium-Linux-x86_64.AppImage", "Consilium-Linux-amd64.deb", "Consilium-Linux-x86_64.rpm"];
  for (const [os, pkg, index] of [["mac", null, 2], ["linux", null, 3], ["linux", "deb", 4], ["linux", "rpm", 5]]) {
    const { u, api, responses, downloads } = fixture(os);
    api.linuxPackageKind = async () => pkg;
    u.setUpdateRepository(alpha);
    const assets = [beta, alpha].flatMap(repo => names.map(name => asset(repo, "v2.0.0", name)));
    responses.push(reply({ ...release(alpha), assets }));
    await u.checkForUpdate();
    await tick();
    assert.deepEqual(downloads, [["v2.0.0", asset(alpha, "v2.0.0", names[index]).browser_download_url, digest]]);
  }
});

const linuxRelease = {
  ...release(alpha),
  assets: ["deb", "rpm", "AppImage"].map(ext => asset(alpha, "v2.0.0", `Consilium.${ext}`)),
};

async function linuxProfile(previous, current) {
  const f = fixture("linux");
  f.api.linuxPackageKind = async () => previous;
  f.u.setUpdateRepository(alpha);
  f.responses.push(reply(linuxRelease, '"same-release"'));
  await f.u.checkForUpdate();
  await tick();
  assert.deepEqual(f.downloads.splice(0), [["v2.0.0", asset(alpha, "v2.0.0", `Consilium.${previous ?? "AppImage"}`).browser_download_url, digest]]);
  // A second installation opens the same profile. Only the persisted cache survives.
  f.u.setUpdateRepository(null);
  f.api.linuxPackageKind = async () => current;
  f.u.setUpdateRepository(alpha);
  return f;
}

test("a Linux package switch bypasses fresh metadata and the previous installer's ETag", options, async () => {
  for (const [previous, current, startup] of [["deb", null, false], [null, "rpm", true], ["rpm", "deb", false]]) {
    const { u, requests, responses, downloads } = await linuxProfile(previous, current);
    responses.push(reply(linuxRelease, '"same-release"'));
    await u.checkForUpdate(false, {}, startup);
    await tick();
    assert.equal(requests.length, 2);
    assert.equal(requests[1].headers["If-None-Match"], undefined);
    const installer = asset(alpha, "v2.0.0", `Consilium.${current ?? "AppImage"}`).browser_download_url;
    assert.deepEqual(downloads, [["v2.0.0", installer, digest]]);
    responses.push(reply(null, null, 304));
    await u.checkForUpdate(true);
    await tick();
    assert.equal(requests[2].headers["If-None-Match"], '"same-release"');
    assert.deepEqual(downloads[1], ["v2.0.0", installer, digest]);
  }
});

test("an unavailable release endpoint cannot revive an incompatible Linux installer", options, async () => {
  for (const failure of [reply(null, null, 503), reply(null, null, 304)]) {
    const { u, responses, downloads } = await linuxProfile("deb", "rpm");
    responses.push(failure);
    await u.checkForUpdate(false, {}, true);
    await tick();
    assert.deepEqual(downloads, []);
  }
});

test("a Linux package change preserves the quota cooldown without retrying the old installer", options, async () => {
  const { u, requests, responses, downloads } = await linuxProfile("rpm", null);
  responses.push(limitedReply(429, { "Retry-After": "3600" }));
  await u.checkForUpdate(false, {}, true);
  await tick();
  await u.checkForUpdate();
  await tick();
  await assert.rejects(u.checkForUpdate(true), /limited update checks/);
  assert.equal(requests.length, 2);
  assert.deepEqual(downloads, []);
});

test("a failed Linux package lookup does not select an AppImage", options, async () => {
  const { u, api, requests, downloads } = await linuxProfile(null, "deb");
  api.linuxPackageKind = async () => { throw new Error("Unavailable"); };
  await u.checkForUpdate();
  await tick();
  assert.deepEqual(downloads, []);
  await assert.rejects(u.checkForUpdate(true), /Linux package/);
  assert.equal(requests.length, 1);
});

test("a source change while resolving Linux package type discards the entire old result", options, async () => {
  const { u, responses, api, downloads, store } = fixture("linux");
  const late = deferred();
  api.linuxPackageKind = () => late.promise;
  u.setUpdateRepository(alpha);
  responses.push(reply({ ...release(alpha), assets: [asset(alpha, "v2.0.0", "Installer.deb")] }));
  const check = u.checkForUpdate(true);
  await tick();
  u.setUpdateRepository(beta);
  late.resolve("deb");
  assert.equal(await check, null);
  assert.equal(store.size, 0);
  assert.deepEqual(downloads, []);
});

test("the source-branch expectation and polling interval are local to each repository", options, async () => {
  const { u, requests, responses } = fixture();
  u.setUpdateRepository(alpha);
  responses.push(reply(release(alpha, "v1.0.0")), reply({ version: "1.1.0" }));
  const pending = await u.checkForUpdate(true);
  assert.equal(pending.url, releaseUrl(alpha));
  assert.equal(pending.unreleased, true);
  assert.equal(requests[1].url, `https://api.github.com/repos/${alpha}/contents/package.json?ref=main`);
  assert.equal(u.expectedRelease(), "1.1.0");
  assert.ok(u.nextUpdateCheckDelay() <= schedule.EXPECTED_INTERVAL_MS);
  u.setUpdateRepository(beta);
  assert.equal(u.expectedRelease(), null);
  assert.equal(u.nextUpdateCheckDelay(), schedule.NORMAL_INTERVAL_MS);
  const late = deferred();
  responses.push(reply(release(beta, "v1.0.0")), late.promise);
  const result = u.checkForUpdate(true);
  await tick();
  u.setUpdateRepository(null);
  assert.equal(requests.at(-1).signal.aborted, true);
  late.resolve(reply({ version: "9.0.0" }));
  assert.equal(await result, null);
  u.setUpdateRepository(beta);
  assert.equal(u.expectedRelease(), null);
});

test("an intermediate release keeps polling for the newer version on main", options, async () => {
  const { u, responses } = fixture();
  u.setUpdateRepository(alpha);
  responses.push(reply(release(alpha, "v1.0.0")), reply({ version: "1.2.0" }));
  await u.checkForUpdate(true);
  assert.equal(u.expectedRelease(), "1.2.0");
  assert.ok(u.nextUpdateCheckDelay() <= schedule.EXPECTED_INTERVAL_MS);

  responses.push(reply(release(alpha, "v1.1.0")));
  const intermediate = await u.checkForUpdate(true);
  assert.equal(intermediate.latest, "v1.1.0");
  assert.equal(u.expectedRelease(), "1.2.0");
  assert.ok(u.nextUpdateCheckDelay() <= schedule.EXPECTED_INTERVAL_MS);

  responses.push(reply(release(alpha, "v1.2.0")));
  await u.checkForUpdate(true);
  assert.equal(u.expectedRelease(), null);
  assert.ok(u.nextUpdateCheckDelay() <= schedule.NORMAL_INTERVAL_MS);
});

test("a manual check cannot report up to date when main's version is unavailable", options, async () => {
  const { u, responses, requests } = fixture();
  u.setUpdateRepository(alpha);
  const current = reply(release(alpha, "v1.0.0"));
  for (const unavailable of [
    reply(null, null, 503),
    reply({ version: "unknown" }),
    { ...reply(null), json: async () => { throw new SyntaxError("Invalid JSON"); } },
  ]) {
    responses.push(current, unavailable);
    await assert.rejects(u.checkForUpdate(true), /package\.json on main/);
  }
  responses.push(current, reply({ version: "1.0.0" }));
  assert.equal(await u.checkForUpdate(true), null);
  assert.equal(requests.length, 8);
});

test("a failed main check keeps fast polling and only reports the error on demand", options, async () => {
  const { u, responses, requests } = fixture();
  u.setUpdateRepository(alpha);
  const current = reply(release(alpha, "v1.0.0"));
  responses.push(current, reply({ version: "1.1.0" }));
  assert.equal((await u.checkForUpdate(true)).unreleased, true);
  responses.push(current, reply(null, null, 503));
  assert.equal(await u.checkForUpdate(false, {}, true), null);
  assert.equal(u.expectedRelease(), "1.1.0");
  responses.push(current, reply(null, null, 503));
  await assert.rejects(u.checkForUpdate(true), /package\.json on main/);
  assert.equal(u.expectedRelease(), "1.1.0");
  assert.ok(u.nextUpdateCheckDelay() <= schedule.EXPECTED_INTERVAL_MS);
  assert.equal(requests.length, 6);
});

test("an old pending stage cannot start or silence another repository's lower version", options, async () => {
  const { u, responses, downloads, api } = fixture();
  const late = deferred();
  api.updateAvailable = () => late.promise;
  u.setUpdateRepository(alpha);
  responses.push(reply(release(alpha, "v7.0.0")), reply(release(alpha, "v8.0.0")), reply(release(beta)));
  await u.checkForUpdate(true);
  await u.checkForUpdate(true);
  u.setUpdateRepository(beta);
  await u.checkForUpdate(true);
  late.resolve(null);
  await tick();
  assert.deepEqual(downloads, [["v2.0.0", asset(beta).browser_download_url, digest]]);
});

test("a failed download from a previous source cannot leak an error or reset the active indicator", options, async () => {
  const { u, responses, api } = fixture();
  const late = deferred(), log = [];
  api.stageReleaseUpdate = () => late.promise;
  u.setUpdateRepository(alpha);
  responses.push(reply(release(alpha)));
  await u.checkForUpdate(true, {
    onDownloadStart: () => log.push("start"), onDownloadEnd: () => log.push("end"), onDownloadFailure: () => log.push("error"),
  });
  await tick();
  u.setUpdateRepository(null);
  assert.deepEqual(log, ["start", "end"]);
  late.reject(new Error("old source"));
  await tick();
  assert.deepEqual(log, ["start", "end"]);
});

test("overlapping forced checks share metadata and cannot overwrite one another", options, async () => {
  const { u, requests, responses, downloads } = fixture();
  u.setUpdateRepository(alpha);
  const late = deferred(), log = [];
  responses.push(late.promise);
  const hooks = { onChecking: (active) => log.push(active) };
  const one = u.checkForUpdate(true, hooks);
  const two = u.checkForUpdate(true, hooks);
  await tick();
  assert.equal(requests.length, 1);
  late.resolve(reply(release(alpha, "v3.0.0")));
  assert.equal((await one).latest, "v3.0.0");
  assert.equal((await two).latest, "v3.0.0");
  await tick();
  assert.deepEqual(log, [true, false]);
  assert.equal(downloads.length, 1);
});

test("manual check after automatic check waits then retains unpublished-version reporting", options, async () => {
  const { u, requests, responses } = fixture();
  u.setUpdateRepository(alpha);
  const late = deferred();
  responses.push(late.promise, reply({ version: "1.1.0" }),
    reply(release(alpha, "v1.0.0")), reply({ version: "1.2.0" }));
  const automatic = u.checkForUpdate(false);
  await tick();
  const manual = u.checkForUpdate(true), another = u.checkForUpdate(true);
  await tick();
  assert.equal(requests.length, 1);
  late.resolve(reply(release(alpha, "v1.0.0")));
  assert.equal(await automatic, null);
  const result = await manual;
  assert.equal(result.latest, "1.2.0");
  assert.equal(result.unreleased, true);
  assert.equal((await another).latest, result.latest);
  assert.equal(u.expectedRelease(), "1.2.0");
  assert.equal(requests.length, 4);
});

test("an automatic check behind a manual check uses the fresh result or recovers from its error", options, async () => {
  for (const fail of [false, true]) {
    const { u, requests, responses, downloads } = fixture();
    u.setUpdateRepository(alpha);
    const late = deferred();
    responses.push(late.promise);
    if (fail) responses.push(reply(release(alpha)));
    const manual = u.checkForUpdate(true);
    const result = manual.catch((error) => error);
    await tick();
    const automatic = u.checkForUpdate(false);
    await tick();
    assert.equal(requests.length, 1);
    late.resolve(fail ? reply(null, null, 500) : reply(release(alpha)));
    if (fail) assert.match(String(await result), /HTTP 500/);
    else assert.equal((await result).latest, "v2.0.0");
    assert.equal((await automatic).latest, "v2.0.0");
    await tick();
    assert.equal(requests.length, fail ? 2 : 1);
    assert.ok(downloads.length >= 1);
  }
});

test("source verification is repeated after waiting for a different check", options, async () => {
  const { u, responses, api, requests, downloads } = fixture();
  u.setUpdateRepository(alpha);
  const late = deferred();
  responses.push(late.promise, reply({ version: "1.1.0" }));
  const automatic = u.checkForUpdate();
  await tick();
  const manual = u.checkForUpdate(true);
  const rejected = assert.rejects(manual, /verify your update repository/);
  await tick();
  api.getUpdateRepository = async () => beta;
  late.resolve(reply(release(alpha, "v1.0.0")));
  await automatic;
  await rejected;
  assert.equal(requests.length, 2);
  assert.equal(downloads.length, 0);
});

test("coalesced checks from a departed source cannot update the new source", options, async () => {
  const { u, requests, responses, downloads } = fixture();
  u.setUpdateRepository(alpha);
  const late = deferred();
  responses.push(late.promise);
  const check = u.checkForUpdate(true);
  const joined = u.checkForUpdate(true);
  await tick();
  assert.equal(requests.length, 1);
  u.setUpdateRepository(beta);
  responses.push(reply(release(beta)));
  assert.equal((await u.checkForUpdate(true)).latest, "v2.0.0");
  late.resolve(reply(release(alpha, "v9.0.0")));
  assert.equal(await joined, null);
  assert.equal(await check, null);
  await tick();
  assert.deepEqual(downloads, [["v2.0.0", asset(beta).browser_download_url, digest]]);
});

test("a departed check ends its indicator once without hiding a newer source's check", options, async () => {
  const { u, responses } = fixture();
  const old = deferred(), active = deferred(), log = [];
  const hooks = { onChecking: (value) => log.push(value) };
  u.setUpdateRepository(alpha);
  responses.push(old.promise);
  const one = u.checkForUpdate(true, hooks);
  await tick();
  u.setUpdateRepository(beta);
  responses.push(active.promise);
  const two = u.checkForUpdate(true, hooks);
  await tick();
  assert.deepEqual(log, [true, false, true]);
  old.resolve(reply(release(alpha)));
  assert.equal(await one, null);
  assert.deepEqual(log, [true, false, true]);
  active.resolve(reply(release(beta)));
  assert.equal((await two).latest, "v2.0.0");
  assert.deepEqual(log, [true, false, true, false]);
});

const limitedReply = (status, headers) => ({ ...reply(null, null, status),
  headers: { get: (name) => headers[name] ?? null },
});

test("a release rate limit defers scheduled and forced checks without querying main", options, async () => {
  const { u, requests, responses, store } = fixture();
  u.setUpdateRepository(alpha);
  responses.push(limitedReply(429, { "Retry-After": "3600" }));
  assert.equal(await u.checkForUpdate(), null);
  assert.equal(requests.length, 1);
  assert.ok(u.nextUpdateCheckDelay() > schedule.NORMAL_INTERVAL_MS);
  assert.equal(await u.checkForUpdate(false, {}, true), null);
  await assert.rejects(u.checkForUpdate(true), /GitHub has limited update checks/);
  assert.equal(requests.length, 1);
  const [key, json] = [...store][0];
  const cache = JSON.parse(json);
  store.set(key, JSON.stringify({ ...cache, retryNotBefore: Date.now() - 1000 }));
  u.setUpdateRepository(null);
  u.setUpdateRepository(alpha);
  responses.push(reply(release(alpha)));
  assert.equal((await u.checkForUpdate(true)).latest, "v2.0.0");
  assert.equal(requests.length, 2);
  assert.equal(JSON.parse(store.get(key)).retryNotBefore, undefined);
});

test("a rate limit on main's package metadata keeps the previous expectation and isolates sources", options, async () => {
  const { u, requests, responses } = fixture();
  u.setUpdateRepository(alpha);
  responses.push(reply(release(alpha, "v1.0.0")), reply({ version: "1.1.0" }));
  assert.equal((await u.checkForUpdate(true)).unreleased, true);
  responses.push(reply(release(alpha, "v1.0.0")), limitedReply(403, {
    "X-RateLimit-Remaining": "0", "X-RateLimit-Reset": String(Math.floor(Date.now() / 1000) + 1800),
  }));
  await assert.rejects(u.checkForUpdate(true), /GitHub has limited update checks/);
  assert.equal(u.expectedRelease(), "1.1.0");
  assert.ok(u.nextUpdateCheckDelay() > schedule.EXPECTED_INTERVAL_MS);
  u.setUpdateRepository(beta);
  responses.push(reply(release(beta)));
  assert.equal((await u.checkForUpdate(true)).latest, "v2.0.0");
  assert.equal(requests.length, 5);
});

test("backoff still applies when browser storage fails", options, async () => {
  const { u, requests, responses, store } = fixture("windows", true);
  u.setUpdateRepository(alpha);
  responses.push(limitedReply(429, { "Retry-After": "3600" }));
  assert.equal(await u.checkForUpdate(), null);
  assert.equal(store.size, 0);
  assert.ok(u.nextUpdateCheckDelay() > schedule.NORMAL_INTERVAL_MS);
  await assert.rejects(u.checkForUpdate(true), /GitHub has limited update checks/);
  assert.equal(requests.length, 1);
});

test("an impossible stored cooldown cannot disable manual or scheduled checks", options, async () => {
  for (const force of [false, true]) {
    const { u, requests, responses, store } = fixture();
    u.setUpdateRepository(alpha);
    responses.push(limitedReply(429, { "Retry-After": "3600" }));
    await u.checkForUpdate();
    const [key] = store.keys();
    const lastCheck = Date.now() - schedule.NORMAL_INTERVAL_MS - 1;
    store.set(key, JSON.stringify({ lastCheck, retryNotBefore: Number.MAX_SAFE_INTEGER }));
    u.setUpdateRepository(null);
    u.setUpdateRepository(alpha);
    responses.push(reply(release(alpha)));
    assert.equal((await u.checkForUpdate(force)).latest, "v2.0.0");
    assert.equal(requests.length, 2);
    assert.equal(JSON.parse(store.get(key)).retryNotBefore, undefined);
  }
});

test("a published release remains available when storage fails without bypassing repository verification", options, async () => {
  const { u, requests, responses, downloads, api, store } = fixture("windows", true);
  u.setUpdateRepository(alpha);
  responses.push(reply(release(alpha), '"approved"'));
  const result = await u.checkForUpdate(true);
  assert.equal(result.latest, "v2.0.0");
  assert.equal(result.unreleased, undefined);
  await tick();
  assert.equal(requests.length, 1);
  assert.equal(store.size, 0);
  assert.deepEqual(downloads, [["v2.0.0", asset(alpha).browser_download_url, digest]]);
  api.getUpdateRepository = async () => beta;
  assert.equal(await u.checkForUpdate(), null);
  await assert.rejects(u.checkForUpdate(true), /verify your update repository/);
  await tick();
  assert.equal(downloads.length, 1);
  assert.equal(requests.length, 1);
  u.setUpdateRepository(beta);
  responses.push(reply({ ...release(beta), assets: [asset(alpha), { ...asset(beta), digest: "bad" }] }));
  assert.equal((await u.checkForUpdate()).latest, "v2.0.0");
  await tick();
  assert.equal(requests[1].headers["If-None-Match"], undefined);
  assert.equal(downloads.length, 1);
});

test("a failed write supersedes stale disk metadata and retains the pending release and backoff", options, async () => {
  const { u, responses, store, downloads, requests } = fixture();
  u.setUpdateRepository(alpha);
  responses.push(reply(release(alpha, "v1.0.0")), reply({ version: "1.1.0" }));
  await u.checkForUpdate(true);
  const setItem = store.set.bind(store);
  store.set = () => { throw new Error("Quota exhausted"); };
  responses.push(reply(release(alpha, "v1.0.0")), reply({ version: "1.2.0" }));
  assert.equal((await u.checkForUpdate(true)).unreleased, true);
  assert.equal(u.expectedRelease(), "1.2.0");
  responses.push(limitedReply(429, { "Retry-After": "3600" }));
  assert.equal(await u.checkForUpdate(), null);
  assert.equal(requests.length, 4);
  await assert.rejects(u.checkForUpdate(true), /GitHub has limited update checks/);
  assert.equal(u.expectedRelease(), "1.2.0");
  assert.ok(u.nextUpdateCheckDelay() > schedule.NORMAL_INTERVAL_MS);
  store.set = setItem;
  await assert.rejects(u.checkForUpdate(true), /GitHub has limited update checks/);
  assert.equal(requests.length, 5);
  assert.equal(downloads.length, 0);
});

test("a storage read failure still allows the verified release to be reused with a conditional request", options, async () => {
  const { u, requests, responses, store } = fixture();
  store.get = () => { throw new Error("Storage unreadable"); };
  u.setUpdateRepository(alpha);
  responses.push(reply(release(alpha), '"active"'));
  assert.equal((await u.checkForUpdate(true)).latest, "v2.0.0");
  assert.equal((await u.checkForUpdate()).latest, "v2.0.0");
  responses.push(reply(null, null, 304));
  assert.equal((await u.checkForUpdate(true)).latest, "v2.0.0");
  assert.equal(requests.length, 2);
  assert.equal(requests[1].headers["If-None-Match"], '"active"');
});
