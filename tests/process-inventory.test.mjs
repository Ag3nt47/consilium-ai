import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  createProcessInventoryReader, processIoRate, processRowsWithRecentCpu, processStatusLabel,
  rememberProcessSample, selectProcessRows,
} from "../src/process-inventory.mjs";

function row(pid, fields = {}) {
  return {
    pid, parent_pid: 1, name: "Worker", start_time_secs: 100, cpu_percent: 4,
    memory_bytes: 1024, io_read_bytes: 1000, io_write_bytes: 0, status: "Run", ...fields,
  };
}

function sample(generation, interval_ms, processes) {
  return { generation, sampled_at_ms: generation * 2000, interval_ms, io_scope: "disk_io", processes };
}

test("all processes remain sortable and values not reported by the OS are last", () => {
  const rows = [
    row(12, { name: "Ordinary worker", cpu_percent: 0 }),
    row(40, { name: "Unmeasured", cpu_percent: null, parent_pid: null, status: null }),
    row(23, { name: "Active worker", cpu_percent: 22.5 }),
  ];
  assert.deepEqual(selectProcessRows(rows, "", "cpu_percent", "desc").map((entry) => entry.pid), [23, 12, 40]);
  assert.deepEqual(selectProcessRows(rows, "", "cpu_percent", "asc").map((entry) => entry.pid), [12, 23, 40]);
  assert.deepEqual(selectProcessRows(rows, "WORKER", "pid", "desc").map((entry) => entry.pid), [23, 12]);
  assert.deepEqual(selectProcessRows(rows, "40", "pid", "asc").map((entry) => entry.pid), [40]);
  assert.deepEqual(rows.map((entry) => entry.pid), [12, 40, 23], "sorting never mutates the cached inventory");
});

test("search uses parent PID and OS status and only a zombie is labelled defunct", () => {
  const rows = [row(10, { parent_pid: 88, status: "Zombie" }), row(20, { status: "Dead" })];
  assert.deepEqual(selectProcessRows(rows, "88", "name", "asc"), [rows[0]]);
  assert.deepEqual(selectProcessRows(rows, "defunct", "status", "asc"), [rows[0]]);
  assert.equal(processStatusLabel("Zombie"), "Defunct (Zombie)");
  assert.equal(processStatusLabel("Dead"), "Dead");
  assert.equal(processStatusLabel(null), "—");
});

test("I/O values use the actual sample interval and do not turn missing measurements into zero", () => {
  assert.equal(processIoRate(3000, 2000), 1500);
  assert.equal(processIoRate(0, 2000), 0);
  assert.equal(processIoRate(null, 2000), null);
  assert.equal(processIoRate(10, null), null);
  assert.equal(processIoRate(10, 0), null);
});

test("recent CPU averages weight three distinct observed intervals for an unchanged process identity", () => {
  const first = sample(10, 1000, [row(1, { cpu_percent: 10 }), row(2), row(3, { start_time_secs: null })]);
  const second = sample(12, 2000, [row(1, { cpu_percent: 20 }), row(2), row(3, { start_time_secs: null })]);
  const third = sample(13, 3000, [row(1, { cpu_percent: 30 }), row(2, { start_time_secs: 200 }), row(3, { start_time_secs: null })]);
  let history = rememberProcessSample([], first);
  history = rememberProcessSample(history, second);
  assert.equal(rememberProcessSample(history, second), history, "reading the cache twice is the same observation");
  assert.equal(processRowsWithRecentCpu(history)[0].recent_cpu_percent, null);
  history = rememberProcessSample(history, third);
  const display = processRowsWithRecentCpu(history);
  assert.equal(display[0].recent_cpu_percent, (10 * 1000 + 20 * 2000 + 30 * 3000) / 6000);
  assert.equal(display[1].recent_cpu_percent, null, "PID reuse cannot inherit the predecessor's CPU");
  assert.equal(display[2].recent_cpu_percent, null, "unknown start time cannot establish identity");
  const fourth = sample(14, 2000, [row(1, { cpu_percent: null })]);
  assert.deepEqual(rememberProcessSample(history, fourth).map((entry) => entry.generation), [12, 13, 14]);
  assert.equal(processRowsWithRecentCpu(rememberProcessSample(history, fourth))[0].recent_cpu_percent, null);
  assert.deepEqual(rememberProcessSample(history, first), [first], "a sampler restart resets local history");
});

test("closing and reopening the process view cannot overlap cached reads, even when a read fails", async () => {
  let calls = 0;
  let resolveRead, rejectRead;
  const read = createProcessInventoryReader(() => {
    calls++;
    return new Promise((resolve, reject) => { resolveRead = resolve; rejectRead = reject; });
  });
  const first = read();
  assert.equal(read(), first);
  assert.equal(calls, 1);
  resolveRead(sample(1, null, []));
  await first;
  const second = read();
  assert.equal(calls, 2);
  rejectRead(new Error("Sample unavailable"));
  await assert.rejects(second, /Sample unavailable/);
  const third = read();
  assert.equal(calls, 3);
  resolveRead(sample(2, 2000, []));
  await third;
});

test("process inventory is mounted only from the explicit System Status dialog", () => {
  const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  const component = app.slice(app.indexOf("function SystemStatusBox"), app.indexOf("// The prompt box keeps its own text"));
  const preview = component.slice(component.indexOf("{!open && preview && createPortal("), component.indexOf("{open && createPortal("));
  const dialog = component.slice(component.indexOf("{open && createPortal("));
  assert.doesNotMatch(preview, /ProcessInventoryView|setShowProcesses/);
  assert.match(dialog, /showProcesses \? <ProcessInventoryView/);
  assert.match(dialog, /onClick=\{\(\) => setShowProcesses\(true\)\}>Processes/);
  const view = readFileSync(new URL("../src/ProcessInventoryView.tsx", import.meta.url), "utf8");
  assert.match(view, /if \(!document.hidden\)[\s\S]*await readProcessInventory\(\)/);
  assert.match(view, /disposed = true;[\s\S]*clearTimeout\(timer\)/);
});
