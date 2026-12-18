import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

test("the automatic startup notification reports its existing checks without launching a miner scan", () => {
  const readBackend = (file) => readFileSync(new URL(`../src-tauri/src/${file}.rs`, import.meta.url), "utf8");
  const startup = readBackend("startup_check");
  const app = readBackend("lib");

  assert.match(app, /tauri::async_runtime::spawn\(startup_check::run\(engine\.clone\(\), data\.clone\(\)\)\)/);
  assert.doesNotMatch(startup, /miner_scan|crypto-miner/i);
  for (const line of ["link_lines(", "agent_line(", "internet_line()", "filter_map(ci_line)", "update::staged(data)", "current_signal_line(waited)"]) {
    assert.ok(startup.includes(line), `Startup report is missing ${line}`);
  }
  assert.match(startup, /engine\.note\(&c\.id, &report\)/);
  assert.match(startup, /signal_chat::send_to_phone\(&report\)/);
});
