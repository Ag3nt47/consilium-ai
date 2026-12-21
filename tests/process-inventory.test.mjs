import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  createProcessInventoryReader, processIoRate, processRowsWithRecentCpu, processStatusLabel,
  processPolicyStatus, processStopStatus, rememberProcessSample, selectProcessRows,
} from "../src/process-inventory.mjs";

function row(pid, fields = {}) {
  return {
    pid, parent_pid: 1, name: "Worker", start_time_secs: 100, cpu_percent: 4, cpu_interval_ms: 2000,
    memory_bytes: 1024, io_read_bytes: 1000, io_write_bytes: 0,
    io_interval_ms: 2000, status: "Run", ...fields,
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

test("process stop status distinguishes an observed exit, an accepted stop and cancellation", () => {
  assert.equal(processStopStatus({ state: "stop_result", outcome: "stopped", receipt_id: "test-receipt" }), "Process exit confirmed. Receipt test-receipt.");
  assert.match(processStopStatus({ state: "stop_result", outcome: "stop_requested", receipt_id: "test-receipt" }), /exit has not been confirmed.*Receipt test-receipt/);
  assert.equal(processStopStatus({ state: "declined" }), "Process stop cancelled.");
  assert.equal(processStopStatus({ state: "failed", detail: "Stale process" }), "Stale process");
});

test("executable policy status reports the stored rule, not an assumed process exit", () => {
  const rule = { executable: { key: "abc", name: "Worker" }, decision: "block", previous: null, revision: 1, last_enforcement: null };
  assert.match(processPolicyStatus({ state: "policy_result", rule, receipt_id: "test-receipt" }), /Block rule saved.*monitor matching running instances/);
  assert.match(processPolicyStatus({ state: "policy_result", rule: { ...rule, decision: "allow" }, receipt_id: "test-receipt" }), /Allow rule saved.*permits matching instances/);
  assert.match(processPolicyStatus({ state: "policy_result", rule: null, receipt_id: "test-receipt" }), /Previous policy removed/);
});

test("I/O values use the actual sample interval and do not turn missing measurements into zero", () => {
  assert.equal(processIoRate(3000, 2000), 1500);
  assert.equal(processIoRate(0, 2000), 0);
  assert.equal(processIoRate(null, 2000), null);
  assert.equal(processIoRate(10, null), null);
  assert.equal(processIoRate(10, 0), null);
  const rows = [row(1, { io_read_bytes: 8000, io_interval_ms: 8000 }),
    row(2, { io_read_bytes: 4000, io_interval_ms: 2000 }),
    row(3, { io_read_bytes: null, io_write_bytes: null, io_interval_ms: null })];
  assert.deepEqual(selectProcessRows(rows, "", "io_read_bytes", "desc").map((entry) => entry.pid), [2, 1, 3]);
  assert.deepEqual(selectProcessRows(rows, "", "io_read_bytes", "asc").map((entry) => entry.pid), [1, 2, 3]);
});

test("recent CPU averages weight three distinct observed intervals for an unchanged process identity", () => {
  const first = sample(10, 1000, [row(1, { cpu_percent: 10, cpu_interval_ms: 1000 }), row(2), row(3, { start_time_secs: null })]);
  const second = sample(12, 2000, [row(1, { cpu_percent: 20, cpu_interval_ms: 4000 }), row(2), row(3, { start_time_secs: null })]);
  const third = sample(13, 3000, [row(1, { cpu_percent: 30, cpu_interval_ms: 3000 }), row(2, { start_time_secs: 200 }), row(3, { start_time_secs: null })]);
  let history = rememberProcessSample([], first);
  history = rememberProcessSample(history, second);
  assert.equal(rememberProcessSample(history, second), history, "reading the cache twice is the same observation");
  assert.equal(processRowsWithRecentCpu(history)[0].recent_cpu_percent, null);
  history = rememberProcessSample(history, third);
  const display = processRowsWithRecentCpu(history);
  assert.equal(display[0].recent_cpu_percent, (10 * 1000 + 20 * 4000 + 30 * 3000) / 8000);
  assert.equal(display[1].recent_cpu_percent, null, "PID reuse cannot inherit the predecessor's CPU");
  assert.equal(display[2].recent_cpu_percent, null, "unknown start time cannot establish identity");
  const fourth = sample(14, 2000, [row(1, { cpu_percent: null })]);
  assert.deepEqual(rememberProcessSample(history, fourth).map((entry) => entry.generation), [12, 13, 14]);
  assert.equal(processRowsWithRecentCpu(rememberProcessSample(history, fourth))[0].recent_cpu_percent, null);
  const unconfirmed = sample(15, 2000, [row(1, { cpu_percent: 40, cpu_interval_ms: null })]);
  assert.equal(processRowsWithRecentCpu(rememberProcessSample(history, unconfirmed))[0].recent_cpu_percent, null);
  assert.deepEqual(rememberProcessSample(history, first), [first], "a sampler restart resets local history");
  const restarted = { ...third, sampled_at_ms: third.sampled_at_ms + 5000 };
  assert.deepEqual(rememberProcessSample(history, restarted), [restarted], "a fast peer restart can reuse the last generation at a new sample time");
  const rule = { executable: { key: "abc", name: "Worker" }, decision: "block", previous: null, revision: 1, last_enforcement: "PID 1: process exit confirmed." };
  const policyUpdate = { ...third, supports_policy: true, policy_rules: [rule] };
  const updated = rememberProcessSample(history, policyUpdate);
  assert.equal(updated.length, history.length, "policy changes never count as another CPU observation");
  assert.equal(updated.at(-1).policy_rules[0], rule);
  assert.equal(processRowsWithRecentCpu(updated)[0].recent_cpu_percent, processRowsWithRecentCpu(history)[0].recent_cpu_percent);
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

test("simultaneous inventory reads coalesce only for the exact selected host", async () => {
  const calls = [];
  const responses = new Map();
  const read = createProcessInventoryReader((host) => {
    calls.push(host);
    return new Promise((resolve) => responses.set(host, resolve));
  });
  const local = read(null);
  const remote = read("remote-node");
  assert.equal(read(null), local);
  assert.equal(read("remote-node"), remote);
  assert.notEqual(local, remote);
  assert.deepEqual(calls, [null, "remote-node"]);
  responses.get("remote-node")(sample(1, 2000, [row(12, { name: "Remote process" })]));
  responses.get(null)(sample(1, 2000, [row(12, { name: "Local process" })]));
  assert.equal((await local).processes[0].name, "Local process");
  assert.equal((await remote).processes[0].name, "Remote process");
  const next = read("remote-node");
  assert.notEqual(next, remote);
  responses.get("remote-node")(sample(2, 2000, []));
  await next;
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
  assert.match(view, /if \(!document.hidden\)[\s\S]*await readProcessInventory\(nodeId\)/);
  assert.match(view, /disposed = true;[\s\S]*clearTimeout\(timer\)/);
  assert.match(view, /nodeId !== null && !peer\?\.connected/);
  assert.match(view, /<ProcessInventorySample key=\{nodeId === null \? "local" : `peer:\$\{nodeId\}`} nodeId=\{nodeId\}/);
  assert.match(view, /api\.remoteProcessInventory\(nodeId\)/);
});
