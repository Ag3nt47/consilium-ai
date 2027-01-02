// Run only the Git fixture and app from this disposable GitHub-hosted Mac.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { existsSync, readFileSync, realpathSync } from "node:fs";
import { dirname, join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { runCleanupTrial } from "./cleanup-trial.mjs";

const { GITHUB_ACTIONS, GITHUB_REPOSITORY, RUNNER_ENVIRONMENT, RUNNER_TEMP, RUNNER_OS, HOME } = process.env;
assert(process.platform === "darwin" && RUNNER_OS === "macOS" && GITHUB_ACTIONS === "true" &&
  GITHUB_REPOSITORY === "Ag3nt47/consilium-ai" && RUNNER_ENVIRONMENT === "github-hosted" && RUNNER_TEMP &&
  HOME && process.argv.length === 4, "Disposable GitHub-hosted Mac required");
for (const name of ["consilium", "Consilium"]) {
  assert(!existsSync(join(HOME, "Library", "Application Support", name, "messaging.json")));
}
const temp = realpathSync(RUNNER_TEMP);
const stageRoot = realpathSync(process.argv[2]);
assert.equal(dirname(stageRoot), temp);
assert(stageRoot.startsWith(join(temp, "consilium-mac-cleanup.")));
const exe = realpathSync(process.argv[3]);
assert.equal(dirname(exe), join(stageRoot, "Consilium.app", "Contents", "MacOS"));
const driver = realpathSync(join(stageRoot, "cleanup-driver"));
assert.equal(dirname(driver), stageRoot);
const digest = () => createHash("sha256").update(readFileSync(exe)).digest("hex");
const installed = digest();
let app;

await runCleanupTrial(async (stage, { root, profile, env, request, id }) => {
  assert.equal(dirname(root), temp);
  assert.equal(realpathSync(profile), join(root, "profile"));
  const isolated = Object.fromEntries(["HOME", "USER", "PATH", "SHELL", "LOGNAME", "TMPDIR", "LANG",
    "GIT_CONFIG_NOSYSTEM", "GIT_CONFIG_GLOBAL", "GIT_TERMINAL_PROMPT"].filter(k => env[k]).map(k => [k, env[k]]));
  Object.assign(isolated, { CONSILIUM_DATA: profile, http_proxy: "http://127.0.0.1:1", https_proxy: "http://127.0.0.1:1" });
  if (stage === "select") {
    app = spawn(exe, [], { cwd: root, env: isolated, stdio: "ignore" });
    await once(app, "spawn");
  }

  function interact(step) {
    assert(app?.pid && app.exitCode === null && app.signalCode === null, "Desktop exited unexpectedly");
    if (step === "approve") {
      assert.match(request, /^\[HUMAN_ONLY\] Clear up after finished work: .+ \(once, ask [a-f0-9]{12}\)$/);
    }
    execFileSync(driver, [String(app.pid), exe, step], {
      cwd: root, timeout: 170_000, stdio: "inherit",
      env: { ...isolated, GITHUB_ACTIONS, GITHUB_REPOSITORY, RUNNER_ENVIRONMENT, RUNNER_OS, RUNNER_TEMP: temp,
        CLEANUP_REQUEST: step === "approve" ? request : "" },
    });
  }

  interact(stage);
  if (stage === "approve") {
    const journal = join(profile, "conversations", id + ".jsonl");
    const until = Date.now() + 60_000;
    while (!readFileSync(journal, "utf8").includes("Deleted 2 pieces.")) {
      assert.equal(app.exitCode, null);
      assert(Date.now() < until, "Missing two-deletion report");
      await delay(250);
    }
    const exit = once(app, "exit", { signal: AbortSignal.timeout(25_000) });
    interact("close");
    assert.deepEqual(await exit, [0, null]);
    const saved = JSON.parse(readFileSync(join(profile, "council.json"), "utf8"));
    assert.deepEqual(saved.members, []);
    assert.equal(saved.auto_install_updates, false);
    assert.equal(saved.auto_run_commands, false);
  }
}, temp).finally(() => {
  if (app?.pid && app.exitCode === null && app.signalCode === null) app.kill("SIGTERM");
});
assert.equal(digest(), installed, "Executable changed during the trial");
console.log("Installed Mac cleanup trial passed. Executable SHA-256", installed);
