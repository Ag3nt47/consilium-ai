#!/usr/bin/env node
// Run the same read-only task audit as the installed app. Board updates use TASK operations.
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";

const installedWindows = process.env.LOCALAPPDATA
  ? join(process.env.LOCALAPPDATA, "Consilium", "consilium.exe")
  : undefined;
const cli = process.argv[2] || (process.platform === "win32" && installedWindows && existsSync(installedWindows)
  ? installedWindows
  : "consilium");
const result = spawnSync(cli, ["task-audit"], { stdio: "inherit" });
if (result.error) {
  process.stderr.write(`Task audit: ${result.error.message}\n`);
}
process.exitCode = result.status ?? 1;
