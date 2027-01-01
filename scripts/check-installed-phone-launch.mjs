// Run only in an isolated Linux X11 session. No phone, account or AI is used.
import assert from "node:assert/strict";
import { execFile, execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { isAbsolute, join } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as delay } from "node:timers/promises";
import { promisify } from "node:util";

const [binary, mode] = process.argv.slice(2);
assert.ok(binary && isAbsolute(binary) && mode === "--isolated-x11" && process.platform === "linux" && process.env.DISPLAY,
  "Use a disposable X11 display and pass /absolute/path/to/consilium --isolated-x11");
process.umask(0o077);
const root = mkdtempSync(join(tmpdir(), "consilium-phone-"));
function directory(name) {
  const dir = join(root, name);
  mkdirSync(dir);
  return dir;
}
const data = directory("profile");
const env = {
  PATH: "/usr/bin:/bin", LANG: "C.UTF-8", DISPLAY: process.env.DISPLAY, XAUTHORITY: process.env.XAUTHORITY,
  XDG_CONFIG_HOME: directory("config"), XDG_CACHE_HOME: directory("cache"), XDG_RUNTIME_DIR: directory("runtime"),
  XDG_DATA_HOME: directory("data"), XDG_STATE_HOME: directory("state"), TMPDIR: directory("temp"),
  GDK_BACKEND: "x11", WEBKIT_DISABLE_DMABUF_RENDERER: "1", LIBGL_ALWAYS_SOFTWARE: "1",
  CONSILIUM_DATA: data, CONSILIUM_SKILLS_DIR: join(data, "skills"),
};
const options = { env, cwd: root, timeout: 15_000 };
const account = "+" + "0".repeat(10);
const sender = randomUUID();
const group = randomUUID();
const receipts = [];
let subscriber, bridgeFailure;
const connections = new Set();
function respond(socket, line) {
  const { id, method, params } = JSON.parse(line);
  let result;
  if (method === "subscribeReceive") {
    assert.ok(!subscriber || subscriber.destroyed);
    subscriber = socket;
    result = 0;
  } else if (method === "version") {
    result = { version: "fixture" };
  } else if (method === "send") {
    assert.ok(params.groupId === group && params.notifySelf === true && !params.attachments);
    if (params.message.startsWith("Consilium: Waiting for confirmation")) receipts.push("pending");
    else if (params.message.startsWith("Consilium: Could not request a launch")) receipts.push("rejected");
    else assert.ok(/^(Consilium: Back online|Startup check on )/.test(params.message), "Unexpected receipt");
    result = { results: [{ type: "SUCCESS", groupId: group, recipientAddress: { uuid: sender } }] };
  } else assert.fail("Unexpected local bridge operation");
  socket.write(JSON.stringify({ jsonrpc: "2.0", id, result }) + "\n");
}
const server = createServer(socket => {
  connections.add(socket);
  socket.on("close", () => connections.delete(socket));
  socket.on("error", () => socket.destroy());
  const lines = createInterface({ input: socket });
  lines.on("error", () => socket.destroy());
  lines.on("line", line => {
    try { respond(socket, line); }
    catch { bridgeFailure = new Error("Unexpected bridge traffic during the trial"); socket.destroy(); }
  });
});
const send = (text, { device = 1, age = 0, files = [], timestamp = Date.now() - age } = {}) => {
  const sentMessage = { groupInfo: { groupId: group }, message: text, timestamp, attachments: files };
  const envelope = { sourceNumber: account, sourceUuid: sender, sourceDevice: device, syncMessage: { sentMessage } };
  subscriber.write(JSON.stringify({ jsonrpc: "2.0", method: "receive",
    params: { subscription: 0, result: { account, envelope } } }) + "\n");
};
let app, windowId;
async function until(description, check) {
  const deadline = Date.now() + 25_000;
  while (Date.now() < deadline) {
    if (bridgeFailure) throw bridgeFailure;
    if (app?.exitCode != null || app?.signalCode) throw Error("Desktop exited during " + description);
    if (await check()) return;
    await delay(100);
  }
  throw Error("Timed out waiting for " + description);
}
const xdo = (...args) => execFileSync("xdotool", args, { encoding: "utf8", timeout: 4000 }).trim();
// Read only this process's window. Leave the event loop free for the subscriber
// health checks during OCR. Never save screenshots or log their text.
const run = promisify(execFile);
const question = /bring the consilium window to the front/i;
const chat = /desktop launch checks/i;
async function readRegion(gravity, crop, layout) {
  assert.equal(xdo("getwindowpid", windowId), String(app.pid));
  const { stdout } = await run("import", ["-window", windowId, "-gravity", gravity, "-crop", crop, "-negate", "png:-"],
    { env: { ...process.env, MAGICK_THREAD_LIMIT: "1" }, encoding: "buffer", timeout: 6000 });
  const recognition = run("tesseract", ["stdin", "stdout", "--psm", layout], {
    env: { ...env, OMP_THREAD_LIMIT: "1" }, timeout: 6000,
  });
  recognition.child.stdin.end(stdout);
  return (await recognition).stdout.replace(/\s+/g, " ");
}
function visible(label, pattern) {
  return until(label, async () => {
    const modal = await readRegion("Center", "440x240+0+0", "6");
    if (pattern === question) return question.test(modal);
    if (question.test(modal)) return false;
    return pattern.test(pattern === chat
      ? await readRegion("NorthWest", "205x38+250+0", "7")
      : await readRegion("South", "310x56+0+16", "11"));
  });
}
function press(...keys) {
  assert.equal(xdo("getwindowpid", windowId), String(app.pid));
  xdo("key", "--window", windowId, ...keys);
}
async function start() {
  subscriber = undefined;
  app = spawn(binary, [], { env, cwd: root, stdio: "ignore" });
  await until("the installed desktop to subscribe", () => subscriber);
  await until("the Consilium window", () => {
    try {
      windowId = xdo("search", "--onlyvisible", "--all", "--pid", String(app.pid), "--name", "^Consilium$");
      return /^\d+$/.test(windowId);
    } catch { return false; }
  });
  xdo("windowfocus", windowId);
  await visible("the new chat without a pending request", chat);
}
async function stop() {
  if (!app || app.exitCode != null || app.signalCode) return;
  const ended = once(app, "exit");
  app.kill();
  const timer = setTimeout(() => app.kill("SIGKILL"), 5000);
  try { await ended; } finally { clearTimeout(timer); }
}
async function expect(expected) {
  await until("a " + expected + " receipt", () => receipts.length);
  assert.deepEqual(receipts.splice(0), [expected]);
}

try {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  writeFileSync(join(data, "council.json"), JSON.stringify({
    members: [], auto_install_updates: false, auto_update_agent_clis: false, auto_update_switchblade: false,
    auto_run_commands: false,
  }));
  console.log(execFileSync(binary, ["--version"], options).toString().trim());
  execFileSync(binary, ["new", "Desktop launch checks"], options);
  writeFileSync(join(data, "messaging.json"), JSON.stringify({
    enabled: true, endpoint: "127.0.0.1:" + server.address().port, account, allowed_acis: [sender],
    auto_forward_decisions: false, groups: { main: group },
  }));
  await start();
  // Each silent input is followed on the same subscription by a known response.
  // The sequence must match exactly, including the absence of an extra receipt.
  send("launch dashboard", { device: 2 });
  send("launch dashboard", { age: 91_000 });
  await expect("rejected");
  send("launch dashboard", { files: [{ id: "dummy" }] });
  await expect("rejected");
  send("action:launch:unknown");
  await expect("rejected");
  const original = Date.now();
  send("launch dashboard", { timestamp: original });
  await expect("pending");
  send("launch dashboard", { timestamp: original });
  send("launch dashboard");
  await expect("rejected");
  console.log("Invalid, duplicate and competing requests checked.");
  await visible("the dashboard question", question);
  press("Escape");
  await visible("the dismissal notice", /dismissed\. nothing was opened/i);
  send("launch dashboard", { timestamp: original });
  const delayed = Date.now() - 75_000;
  send("launch dashboard", { timestamp: delayed });
  await expect("pending");
  console.log("Delayed request reached the desktop after dismissal.");
  await visible("the delayed question", question);
  send("launch dashboard");
  await expect("rejected");
  await delay(Math.max(0, delayed + 90_000 - Date.now()));
  await visible("the chat after expiry", chat);
  const outstanding = Date.now();
  send("launch dashboard", { timestamp: outstanding });
  await expect("pending");
  await visible("a pending question before restart", question);
  await stop();
  await start();
  send("launch dashboard");
  await expect("pending");
  assert.ok(Date.now() - outstanding < 90_000, "The pre-restart request must still be within its lifetime");
  console.log("A fresh request was accepted on restart.");
  await visible("a fresh dashboard question", question);
  press("Tab", "Tab", "space");
  await visible("the approved dashboard notice", /brought consilium to the front/i);
  await stop();
  if (bridgeFailure) throw bridgeFailure;
  assert.deepEqual(receipts, []);
  const dir = join(data, "conversations");
  const logs = readdirSync(dir).filter(name => name.endsWith(".jsonl"));
  assert.equal(logs.length, 1);
  const events = readFileSync(join(dir, logs[0]), "utf8").trim().split("\n").filter(Boolean).map(line => JSON.parse(line));
  assert.ok(events.length && events.every(event => event.kind === "system" && !/launch dashboard|action:launch/i.test(event.text)));
  console.log("Dismissal, expiry, restart and decision checked. No request in chat.");
} finally {
  await stop();
  for (const socket of connections) socket.destroy();
  server.close();
  rmSync(root, { recursive: true, force: true, maxRetries: 2 });
}
