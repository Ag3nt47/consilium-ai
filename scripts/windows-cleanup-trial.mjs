// Installed acceptance only. No existing profile, executable argument, or arbitrary request.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { existsSync, readFileSync, realpathSync } from "node:fs";
import { dirname, join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { runCleanupTrial } from "./cleanup-trial.mjs";

const { GITHUB_ACTIONS, RUNNER_ENVIRONMENT, RUNNER_TEMP, RUNNER_OS, LOCALAPPDATA, APPDATA } = process.env;
assert(process.platform === "win32" && RUNNER_OS === "Windows" && GITHUB_ACTIONS === "true"
  && RUNNER_ENVIRONMENT === "github-hosted" && RUNNER_TEMP && APPDATA && LOCALAPPDATA && process.argv.length === 2,
  "Use only on a disposable GitHub-hosted Windows runner");
assert(!existsSync(join(APPDATA, "consilium", "messaging.json")), "Unexpected shared Signal profile");
const temp = realpathSync(RUNNER_TEMP);
const exe = realpathSync(join(LOCALAPPDATA, "Consilium", "consilium.exe"));
const digest = () => createHash("sha256").update(readFileSync(exe)).digest("hex");
const installed = digest();
const driver = fileURLToPath(new URL("./windows-cleanup-uia.ps1", import.meta.url));
let app;
function interact(step, request = "") {
  assert.equal(app.exitCode, null, "Installed application closed unexpectedly");
  execFileSync("powershell.exe", [
    "-NoProfile", "-NonInteractive", "-STA", "-File", driver,
    "-AppPid", String(app.pid), "-Step", step,
  ], { env: { ...process.env, CLEANUP_REQUEST: request }, timeout: 160_000, windowsHide: true, stdio: "inherit" });
}

try {
  await runCleanupTrial(async (stage, { root, profile, env, request, id }) => {
    if (stage === "select") {
      assert.equal(dirname(root), temp);
      assert.equal(realpathSync(profile), join(root, "profile"));
      const isolated = { ...env, CONSILIUM_DATA: profile, WEBVIEW2_USER_DATA_FOLDER: join(root, "webview"),
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--force-renderer-accessibility" };
      delete isolated.WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER;
      app = spawn(exe, [], { cwd: root, env: isolated, stdio: "ignore" });
      await once(app, "spawn");
    }
    interact(stage, request);
    if (stage === "approve") {
      // The engine rechecks copies in a background job after answering the card.
      const journal = join(profile, "conversations", id + ".jsonl");
      const deadline = Date.now() + 60_000;
      while (!readFileSync(journal, "utf8").includes("Deleted 2 pieces.")) {
        assert.equal(app.exitCode, null);
        assert(Date.now() < deadline, "Missing native two-deletion report");
        await delay(250);
      }
      const exit = once(app, "exit");
      interact("close");
      assert.deepEqual(await exit, [0, null]);
      const saved = JSON.parse(readFileSync(join(profile, "council.json"), "utf8"));
      assert.deepEqual(saved.members, []);
      assert.equal(saved.auto_install_updates, false);
      assert.equal(saved.auto_run_commands, false);
    }
  }, temp);
  assert.equal(digest(), installed, "Executable changed during the trial");
  console.log("Installed cleanup trial passed. Executable SHA-256", installed);
} finally {
  if (app?.pid && app.exitCode === null) interact("close");
}
