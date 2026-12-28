import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  LEDGER_VERSION,
  matchesOrigin,
  readUpdateRepository,
  publishBranch,
  safePart,
  stagedMatches,
  upsertCandidate,
  validCandidate,
} from "../scripts/offline-update.mjs";

const root = fileURLToPath(new URL("..", import.meta.url));
const source = "Alice/My-App";

const candidate = (overrides = {}) => ({
  schema: LEDGER_VERSION,
  id: "a".repeat(12),
  repo: "/work/consilium",
  remote: "https://github.com/Alice/My-App.git",
  commit: "a".repeat(40),
  base_commit: "b".repeat(40),
  local_branch: "ai/local/work",
  publish_branch: "ai/offline/laptop/20261213t120000-aaaaaaaaaaaa",
  target_branch: "main",
  title: "Offline update",
  version: "0.3.77",
  build_number: 900,
  queued_at_ms: 1_797_163_200_000,
  checks: ["secrets", "parity", "tests", "build"].map((name) => ({ name, ok: true })),
  state: "pending",
  detail: "waiting",
  ...overrides,
});

test("offline candidates need an explicitly selected repository, immutable commits, checks, and a PR to main", () => {
  assert.equal(validCandidate(candidate(), source), true);
  assert.equal(validCandidate(candidate()), false);
  assert.equal(validCandidate(candidate(), "bob/My-App"), false);
  for (const override of [
    { remote: "https://example.com/other.git" }, { commit: "a".repeat(12) },
    { target_branch: "release" }, { publish_branch: "main" }, { publish_branch: "ai/offline/a/branch." },
    { publish_branch: "ai/offline/a/branch.lock" }, { checks: [{ name: "tests", ok: false }] },
    { pr_url: "https://github.com/bob/My-App/pull/2" },
    { pr_url: "https://github.com/Alice/My-App/pull/7/../../other" },
  ]) assert.equal(validCandidate(candidate(override), source), false, JSON.stringify(override));
});

test("both origin URLs must each name only the selected GitHub repository", () => {
  const fetch = candidate().remote;
  for (const remote of [
    fetch, "https://github.com/alice/MY-app",
    "git@github.com:Alice/My-App.git", // consilium-allow-secret-scan (test GitHub SSH remote)
    "ssh://git@github.com/Alice/My-App.git", // consilium-allow-secret-scan (test GitHub SSH URL)
  ]) assert.equal(matchesOrigin(source, remote, fetch), true);
  for (const other of [
    "https://github.com/bob/My-App", "https://github.com/Alice/other", "https://github.com/Alice/My-App.git.git",
    "https://github.com/Alice/My-App?x", "https://github.com/Alice/My-App/../other",
    "https://github.com.invalid/Alice/My-App", "https://github.com/Alice/My-App#fragment",
    fetch + "\n" + fetch, "http://github.com/Alice/My-App", "file:///Alice/My-App",
  ]) {
    assert.equal(matchesOrigin(source, fetch, other), false, other);
    assert.equal(matchesOrigin(source, other, fetch), false, other);
  }
  assert.equal(matchesOrigin(null, fetch, fetch), false);
});

test("the CLI reads only the explicit, valid local setting and status hides inactive queues", (t) => {
  const data = mkdtempSync(join(tmpdir(), "consilium-offline-source-"));
  t.after(() => rmSync(data, { recursive: true, force: true }));
  const path = join(data, "update-source.json");
  const cli = (mode) => spawnSync(process.execPath, [join(root, "scripts/offline-update.mjs"), mode], {
    env: { ...process.env, CONSILIUM_DATA: data, PATH: "" }, encoding: "utf8",
  });
  assert.equal(readUpdateRepository(data), null);
  const prepare = cli("prepare");
  assert.equal(prepare.status, 1);
  assert.match(prepare.stderr, /Choose a GitHub repository/);
  for (const invalid of [
    "invalid", "null", '{"repository":"a/b","unexpected":true}', '{"repository":"a/b","repository":"c/d"}',
    '{"repository":"../example"}', '{"repository":"a/project.git"}', '{"repository":"a/b"}' + " ".repeat(1024),
  ]) {
    writeFileSync(path, invalid);
    assert.equal(readUpdateRepository(data), null, invalid);
  }
  writeFileSync(path, JSON.stringify({ repository: source }));
  assert.equal(readUpdateRepository(data), source);
  mkdirSync(join(data, "offline-updates"));
  writeFileSync(join(data, "offline-updates/candidates.json"), JSON.stringify({ version: 1, candidates: [
    candidate({ detail: "selected queue" }), candidate({ remote: "https://github.com/Bob/My-App.git", detail: "inactive queue" }),
  ] }));
  const status = cli("status");
  assert.equal(status.status, 0, status.stderr);
  assert.match(status.stdout, /selected queue/);
  assert.doesNotMatch(status.stdout, /inactive queue/);
});

test("publish branches are deterministic, bounded, and cannot inject ref syntax", () => {
  const branch = publishBranch("Luke's Mac / ../../main", "a".repeat(40), Date.UTC(2026, 11, 13, 12));
  assert.equal(branch, "ai/offline/luke-s-mac-----main/20261213t120000-aaaaaaaaaaaa");
  assert.match(branch, /^ai\/offline\/[a-z0-9._-]+\/[a-z0-9._-]+$/);
  assert.throws(() => publishBranch("mac", "abc", Date.now()), /full Git commit/);
  assert.equal(safePart("///", "host"), "host");
  assert.equal(safePart("refs.lock"), "refs-lock");
});

test("a queued candidate must match the exact clean staged build", () => {
  const commit = "a".repeat(40);
  assert.equal(stagedMatches({ version: "0.3.77", number: 900, commit: commit.slice(0, 12) }, "0.3.77", commit, 900), true);
  assert.equal(stagedMatches({ version: "0.3.77", number: 900, commit: `${commit.slice(0, 12)}+dirty` }, "0.3.77", commit, 900), false);
  assert.equal(stagedMatches({ version: "0.3.77", number: 899, commit: commit.slice(0, 12) }, "0.3.77", commit, 900), false);
});

test("queue writes are idempotent per source commit and discard malformed old entries", () => {
  const first = candidate({
    state: "published",
    detail: "awaiting CI",
    pr_url: "https://github.com/Alice/My-App/pull/1",
    installed_at_ms: 8,
  });
  const second = candidate({
    repo: first.repo + "-retry",
    publish_branch: "ai/offline/test/rebuilt",
    queued_at_ms: first.queued_at_ms + 1,
  });
  const ledger = upsertCandidate({ version: 1, candidates: [{ nope: true }, first] }, second, source);
  assert.equal(ledger.version, 1);
  assert.equal(ledger.candidates.length, 1);
  assert.equal(ledger.candidates[0].repo, second.repo);
  assert.equal(ledger.candidates[0].publish_branch, first.publish_branch);
  assert.equal(ledger.candidates[0].queued_at_ms, first.queued_at_ms);
  assert.equal(ledger.candidates[0].state, "published");
  assert.equal(ledger.candidates[0].pr_url, first.pr_url);
  assert.equal(ledger.candidates[0].installed_at_ms, first.installed_at_ms);
  const fromBob = candidate({ remote: "https://github.com/Bob/My-App", repo: "/work/bob" });
  assert.throws(() => upsertCandidate(ledger, fromBob, source), /selected update repository/);
  assert.throws(() => upsertCandidate(ledger, second), /selected update repository/);
  const both = upsertCandidate(ledger, fromBob, "Bob/My-App");
  assert.equal(both.candidates.length, 2);
  assert.equal(both.candidates[0].pr_url, first.pr_url);
  assert.equal(both.candidates[1].pr_url, undefined);
});

test("the app retries after reconnect, exposes status, and keeps GitHub main behind a PR", () => {
  const backend = readFileSync(join(root, "src-tauri/src/offline_update.rs"), "utf8");
  const lib = readFileSync(join(root, "src-tauri/src/lib.rs"), "utf8");
  const api = readFileSync(join(root, "src/api.ts"), "utf8");
  const app = readFileSync(join(root, "src/App.tsx"), "utf8");
  assert.match(lib, /offline_update::start\(/);
  assert.match(lib, /offline_update_status/);
  assert.match(api, /invoke<OfflineUpdateStatus>\("offline_update_status"\)/);
  assert.match(app, /Offline local-AI updates/);
  assert.match(backend, /format!\(\s*"\{\}:refs\/heads\/\{\}"/);
  assert.ok(backend.includes('"--base".into(),') && backend.includes('"main".into(),'));
  assert.doesNotMatch(backend, /git\(candidate, &\["push", "--force"/);
  assert.match(backend, /GitHub CI and independent review still gate/);
});
