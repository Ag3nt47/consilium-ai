import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  LEDGER_VERSION,
  TRUSTED_REMOTES,
  publishBranch,
  safePart,
  stagedMatches,
  upsertCandidate,
  validCandidate,
} from "../scripts/offline-update.mjs";

const root = fileURLToPath(new URL("..", import.meta.url));

const candidate = (overrides = {}) => ({
  schema: LEDGER_VERSION,
  id: "a".repeat(12),
  repo: "/work/consilium",
  remote: "https://github.com/Ag3nt47/consilium-ai.git",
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

test("offline candidates pin a trusted repository, immutable commits, checks, and main as the PR target", () => {
  assert.equal(validCandidate(candidate()), true);
  assert.equal(validCandidate(candidate({ remote: "https://example.com/other.git" })), false);
  assert.equal(validCandidate(candidate({ commit: "a".repeat(12) })), false);
  assert.equal(validCandidate(candidate({ target_branch: "release" })), false);
  assert.equal(validCandidate(candidate({ publish_branch: "main" })), false);
  assert.equal(validCandidate(candidate({ checks: [{ name: "tests", ok: false }] })), false);
  assert.ok(TRUSTED_REMOTES.has("git@github.com:Ag3nt47/consilium-ai.git")); // consilium-allow-secret-scan (test GitHub SSH remote)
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
    pr_url: "https://github.com/Ag3nt47/consilium-ai/pull/1",
    installed_at_ms: 8,
  });
  const second = candidate({
    repo: first.repo + "-retry",
    publish_branch: "ai/offline/test/rebuilt",
    queued_at_ms: first.queued_at_ms + 1,
  });
  const ledger = upsertCandidate({ version: 1, candidates: [{ nope: true }, first] }, second);
  assert.equal(ledger.version, 1);
  assert.equal(ledger.candidates.length, 1);
  assert.equal(ledger.candidates[0].repo, second.repo);
  assert.equal(ledger.candidates[0].publish_branch, first.publish_branch);
  assert.equal(ledger.candidates[0].queued_at_ms, first.queued_at_ms);
  assert.equal(ledger.candidates[0].state, "published");
  assert.equal(ledger.candidates[0].pr_url, first.pr_url);
  assert.equal(ledger.candidates[0].installed_at_ms, first.installed_at_ms);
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
