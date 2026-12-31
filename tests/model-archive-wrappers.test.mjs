import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";

test("the model archive wrapper preserves the tag, folder, explicit apply flag and exit code", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "consilium-archive-cli-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const windows = process.platform === "win32";
  const shell = windows ? join(process.env.SystemRoot, "System32/WindowsPowerShell/v1.0/powershell.exe") : "/bin/sh";
  const wrapper = windows
    ? ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", resolve("scripts/move-local-ai.ps1")]
    : [resolve("scripts/move-local-ai.sh")];
  // Only the stub can be found. No command in this test has access to a real model store.
  writeFileSync(join(dir, windows ? "consilium.cmd" : "consilium"), windows
    ? '@echo off\r\n:next\r\nif "%~1"=="" exit /b 17\r\necho(%~1\r\nshift\r\ngoto next\r\n'
    : '#!/bin/sh\nprintf "%s\\n" "$@"\nexit 17\n', { mode: 0o755 });
  for (const action of ["move", "restore"]) {
    for (const apply of [false, true]) {
      const args = [action, "org/example:7b", "External Drive"];
      const result = spawnSync(shell, [...wrapper, ...args, ...(apply ? [windows ? "-Apply" : "--apply"] : [])], {
        cwd: dir, encoding: "utf8", env: { ...process.env, PATH: dir },
      });
      assert.equal(result.status, 17, result.stderr || result.error?.message);
      assert.deepEqual(result.stdout.trimEnd().split(/\r?\n/), ["model-archive", ...args, ...(apply ? ["--apply"] : [])]);
    }
  }
});
