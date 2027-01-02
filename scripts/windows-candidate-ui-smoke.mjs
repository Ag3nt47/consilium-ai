// Exercise an installed candidate's real Windows WebView and Tauri commands.
// This script is intentionally limited to disposable GitHub-hosted Windows runners.
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { createReadStream } from "node:fs";
import { access, mkdir, mkdtemp, readdir, readFile, realpath, rm, stat, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { totalmem } from "node:os";
import { isAbsolute, join, relative, resolve, sep } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath, pathToFileURL } from "node:url";

const fixtureId = "memoryfixture";
const fixtureName = "Memory fixture";
const fallbackIds = ["fixturecoder", "fixturebackupone", "fixturebackuptwo"];
const fallbackNames = ["Fixture coder", "Fixture backup one", "Fixture backup two"];
const fallbackTrigger = ".local-ai-preferences-trigger";
const fallbackDialog = ".local-ai-preferences";
const add = '[aria-label="Add an AI or device"]';
const power = '[aria-label="Turn On Memory fixture"]';
const warning = '[role="alertdialog"]';
const cancel = warning + " .confirm-actions .btn:not(.primary)";
const gib = 1024 ** 3;

export function parseArguments(args) {
  const options = {};
  for (let index = 0; index < args.length; index += 2) {
    const key = args[index];
    const value = args[index + 1];
    assert(["--exe", "--candidate-commit", "--receipt", "--case"].includes(key) && value && !options[key],
      "Expected --exe, --candidate-commit, --case and --receipt, each with one value");
    options[key] = value;
  }
  assert(isAbsolute(options["--exe"] ?? ""), "Candidate executable must have an absolute path");
  assert(/^[0-9a-f]{40}$/.test(options["--candidate-commit"] ?? ""), "Expected exact full candidate SHA");
  assert(isAbsolute(options["--receipt"] ?? ""), "Receipt path must be absolute");
  assert(["low-memory", "local-fallback", "clipboard-image"].includes(options["--case"]), "Unknown native UI acceptance case");
  return { exe: options["--exe"], commit: options["--candidate-commit"], receipt: options["--receipt"], testCase: options["--case"] };
}

export function fixtureSettings(baseUrl, launcher) {
  return {
    council: {
      members: [], local_joined: [fixtureId], auto_install_updates: false,
      auto_continue: false, auto_run_commands: false,
    },
    customAis: [{
      id: fixtureId, name: fixtureName, base_url: baseUrl, model: "fixture-local",
      local: true, host: "local", launcher,
    }],
  };
}

export function fallbackFixtureSettings(baseUrl) {
  return {
    council: {
      members: fallbackIds, local_joined: fallbackIds, auto_install_updates: false,
      auto_continue: false, auto_run_commands: false,
    },
    customAis: fallbackIds.map((id, index) => ({
      id, name: fallbackNames[index], base_url: baseUrl, model: "fixture-local",
      local: true, host: "local",
    })),
  };
}

export async function seedClipboardChat(data) {
  const dir = join(data, "conversations");
  await mkdir(dir);
  const id = randomUUID();
  const now = Date.now();
  await writeFile(join(dir, id + ".json"), JSON.stringify({
    id, title: "Clipboard fixture", created: now, updated: now,
  }), { flag: "wx" });
  await writeFile(join(dir, id + ".jsonl"), "", { flag: "wx" });
  return id;
}

// Read the final state after normal exit, independent of the UI Automation driver.
export async function verifyClipboardChat(data, id, evidence, phase) {
  const delayed = {};
  if (phase !== undefined) {
    assert(["control", "candidate"].includes(phase), "Unknown clipboard test phase");
    assert(Number.isSafeInteger(evidence.delay_ms) && evidence.delay_ms >= 2000 && evidence.delay_ms <= 25000,
      "Delayed image timing out of bounds");
    Object.assign(delayed, {
      phase, cancellation_before_reply: true, delay_ms: evidence.delay_ms, late_draft: false,
      late_files: phase === "control" ? 1 : 0,
    });
  }
  const dir = join(data, "conversations");
  const entries = await readdir(dir);
  assert.deepEqual(entries.filter(file => file.endsWith(".jsonl")), [id + ".jsonl"], "Unexpected chat journals");
  const events = (await readFile(join(dir, id + ".jsonl"), "utf8")).split(/\r?\n/).filter(Boolean).map(line => JSON.parse(line));
  assert(events.every(event => event.kind === "system" && event.conversation === id), "Message entered the chat");
  assert.deepEqual(entries.filter(file => file.endsWith(".files")), [id + ".files"], "Attachment in the wrong chat");
  const folder = join(dir, id + ".files");
  const files = await readdir(folder);
  assert.equal(files.length, 1, "Expected a single attachment");
  assert.match(files[0], /^[a-f0-9]{8}-clipboard-1\.png$/);
  const file = join(folder, files[0]);
  const digest = await sha256(file);
  assert.deepEqual(evidence, {
    ...delayed, draft_shown: phase !== "control", png_sha256: digest, width: 41, height: 31, pixels_checked: 1271,
  }, "The saved PNG or visible draft differs from the UI check");
  return { ...evidence, png_bytes: (await stat(file)).size, chat_messages: 0 };
}

export function sparseLength(physicalMemory) {
  assert(Number.isSafeInteger(physicalMemory) && physicalMemory > 0, "Invalid physical memory size");
  const length = (Math.ceil(physicalMemory / gib) + 8) * gib;
  assert(Number.isSafeInteger(length), "Fixture weights would exceed supported size");
  return length;
}

export function chooseCdpTarget(targets, port) {
  const matches = targets.filter((target) => {
    try {
      const url = new URL(target.url);
      const socket = new URL(target.webSocketDebuggerUrl);
      return target.type === "page" && url.hostname === "tauri.localhost"
        && ["http:", "https:"].includes(url.protocol)
        && socket.protocol === "ws:" && socket.hostname === "127.0.0.1"
        && Number(socket.port) === port && socket.pathname.startsWith("/devtools/page/");
    } catch {
      return false;
    }
  });
  assert(matches.length <= 1, "More than one matching WebView target");
  return matches[0]?.webSocketDebuggerUrl;
}

function powershell(script, variables = {}) {
  return execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", script], {
    env: { ...process.env, ...variables }, encoding: "utf8", windowsHide: true, timeout: 30_000,
  }).trim();
}

function assertHostedRunner() {
  assert(process.platform === "win32" && process.env.RUNNER_OS === "Windows"
    && process.env.GITHUB_ACTIONS === "true" && process.env.RUNNER_ENVIRONMENT === "github-hosted"
    && isAbsolute(process.env.RUNNER_TEMP ?? ""),
  "This native test requires a disposable GitHub-hosted Windows runner");
  powershell(String.raw`
    $ErrorActionPreference = 'Stop'
    $roaming = [Environment]::GetFolderPath([Environment+SpecialFolder]::ApplicationData)
    if (!$roaming -or (Test-Path -LiteralPath (Join-Path $roaming 'consilium\messaging.json'))) {
      throw 'A shared Signal configuration exists or the Windows profile is unavailable.'
    }
  `);
}

function createSparseWeights(path, length) {
  // The real backend uses only metadata.length. Mark the empty file sparse before extending it,
  // and verify allocation with Windows' GetCompressedFileSizeW before starting the candidate.
  powershell(String.raw`
    $ErrorActionPreference = 'Stop'
    $path = $env:CONSILIUM_FIXTURE_WEIGHTS
    $length = [long]$env:CONSILIUM_FIXTURE_WEIGHT_LENGTH
    $file = [IO.File]::Open($path, [IO.FileMode]::CreateNew)
    $file.Dispose()
    & fsutil.exe sparse setflag $path | Out-Null
    if ($LASTEXITCODE -ne 0 -or -not ((Get-Item -LiteralPath $path).Attributes -band [IO.FileAttributes]::SparseFile)) {
      throw 'Could not mark fixture weights sparse; will not extend the file.'
    }
    $file = [IO.File]::Open($path, [IO.FileMode]::Open)
    try { $file.SetLength($length) } finally { $file.Dispose() }
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FixtureDiskSize {
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, SetLastError = true)]
    public static extern uint GetCompressedFileSizeW(string filename, out uint high);
}
'@
    [uint32]$high = 0
    $low = [FixtureDiskSize]::GetCompressedFileSizeW($path, [ref]$high)
    $item = Get-Item -LiteralPath $path
    if ($low -ne 0 -or $high -ne 0 -or $item.Length -ne $length -or
        -not ($item.Attributes -band [IO.FileAttributes]::SparseFile)) {
      throw 'Fixture weights are not a fully unallocated sparse file.'
    }
  `, { CONSILIUM_FIXTURE_WEIGHTS: path, CONSILIUM_FIXTURE_WEIGHT_LENGTH: String(length) });
}

async function listen(server) {
  await new Promise((resolveListen, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolveListen);
  });
  return server.address().port;
}

async function closeServer(server) {
  if (!server?.listening) return;
  server.closeAllConnections();
  await new Promise((resolveClose) => server.close(resolveClose));
}

async function unusedPort() {
  const reservation = createServer();
  const port = await listen(reservation);
  await closeServer(reservation);
  return port;
}

async function sha256(path) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest("hex");
}

async function waitFor(read, description, timeoutMs = 20_000) {
  const deadline = Date.now() + timeoutMs;
  do {
    const value = await read();
    if (value) return value;
    await delay(150);
  } while (Date.now() < deadline);
  throw Error("Timed out waiting for " + description);
}

async function attach(port, child) {
  let observation = "No HTTP response from the loopback debugging port";
  let endpoint;
  try {
    endpoint = await waitFor(async () => {
      assert(child.exitCode === null, "Candidate exited before opening its WebView");
      let response;
      try {
        response = await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(1000) });
        if (!response.ok) {
          observation = "Debugging endpoint HTTP status " + response.status;
          return null;
        }
      } catch {
        return null;
      }
      const targets = await response.json();
      observation = "Debugging targets: " + JSON.stringify(targets.map((target) => {
        let host = "";
        let socketHost = "";
        try { host = new URL(target.url).hostname; } catch {}
        try { socketHost = new URL(target.webSocketDebuggerUrl).hostname; } catch {}
        return { type: target.type, host, socketHost };
      }));
      return chooseCdpTarget(targets, port);
    }, "candidate WebView debugging endpoint", 30_000);
  } catch (error) {
    console.log("WebView CDP observation:", observation);
    throw error;
  }
  const socket = new WebSocket(endpoint);
  await new Promise((resolveOpen, reject) => {
    const timer = setTimeout(() => reject(new Error("WebView debugging connection timed out")), 5000);
    socket.addEventListener("open", () => { clearTimeout(timer); resolveOpen(); }, { once: true });
    socket.addEventListener("error", () => { clearTimeout(timer); reject(new Error("WebView debugging connection failed")); }, { once: true });
  });
  let next = 0;
  const pending = new Map();
  socket.addEventListener("message", (event) => {
    const data = JSON.parse(event.data);
    const request = pending.get(data.id);
    if (!request) return;
    pending.delete(data.id);
    clearTimeout(request.timer);
    if (data.error) request.reject(new Error(data.error.message));
    else request.resolve(data.result);
  });
  socket.addEventListener("close", () => {
    for (const request of pending.values()) {
      clearTimeout(request.timer);
      request.reject(new Error("WebView debugging connection closed"));
    }
    pending.clear();
  });
  const call = (method, params = {}) => new Promise((resolveCall, reject) => {
    const id = ++next;
    const timer = setTimeout(() => { pending.delete(id); reject(new Error("CDP request timed out: " + method)); }, 5000);
    pending.set(id, { resolve: resolveCall, reject, timer });
    try {
      socket.send(JSON.stringify({ id, method, params }));
    } catch (error) {
      pending.delete(id);
      clearTimeout(timer);
      reject(error);
    }
  });
  return {
    async evaluate(expression) {
      const response = await call("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
      assert(!response.exceptionDetails, response.exceptionDetails?.exception?.description ?? "WebView expression failed");
      return response.result.value;
    },
    call,
    close: () => socket.close(),
  };
}

function webviewProcessObservation(child, port) {
  try {
    // Report whether the browser process inherited the debugging flag, without printing
    // process command lines or touching the machine's WebView policy.
    return powershell(String.raw`
      $tree = @([int]$env:CONSILIUM_FIXTURE_PID)
      $inventory = @(Get-CimInstance Win32_Process)
      do {
        $before = $tree.Count
        foreach ($item in $inventory) {
          if ($item.ParentProcessId -in $tree -and $item.ProcessId -notin $tree) {
            $tree += $item.ProcessId
          }
        }
      } while ($tree.Count -gt $before)
      $inventory | Where-Object { $_.ProcessId -in $tree -and $_.Name -like 'msedgewebview2*' } |
        ForEach-Object { [pscustomobject]@{
          pid = $_.ProcessId
          debug_flag = $_.CommandLine -like "*--remote-debugging-port=$env:CONSILIUM_FIXTURE_CDP*"
          renderer = $_.CommandLine -like '*--type=renderer*'
        } } | ConvertTo-Json -Compress
    `, { CONSILIUM_FIXTURE_PID: String(child.pid), CONSILIUM_FIXTURE_CDP: String(port) });
  } catch {
    return "WebView process inventory unavailable";
  }
}

async function runNativeAccessibility(testCase, child, exe, data, marker, fixturePath) {
  const script = fileURLToPath(new URL("./windows-candidate-uia.ps1", import.meta.url));
  const evidence = join(fixturePath, `uia-${testCase}.json`);
  const driver = spawn("powershell.exe", [
    "-NoProfile", "-NonInteractive", "-STA", "-File", script,
    "-Case", testCase, "-CandidatePid", String(child.pid), "-Exe", exe,
    "-Profile", data, "-Marker", marker, "-Evidence", evidence,
  ], { windowsHide: true, stdio: "inherit" });
  await new Promise((resolveDriver, reject) => {
    const timer = setTimeout(() => {
      driver.kill();
      reject(new Error("Native UI Automation timed out: " + testCase));
    }, 240_000);
    driver.once("exit", (code) => {
      clearTimeout(timer);
      if (code === 0) resolveDriver();
      else reject(new Error("Native UI Automation failed: " + testCase));
    });
    driver.once("error", (error) => { clearTimeout(timer); reject(error); });
  });
  // Windows PowerShell 5.1 writes a UTF-8 BOM.
  return JSON.parse((await readFile(evidence, "utf8")).replace(/^\uFEFF/, ""));
}

// All selectors are fixed above. Serialize them as JS string literals for CDP expressions.
const literal = (value) => JSON.stringify(value).replace(/[<>\b\f\n\r\t\0\u2028\u2029]/g,
  (char) => "\\u" + char.charCodeAt(0).toString(16).padStart(4, "0"));

function realUi(page) {
  const evaluate = page.evaluate;
  async function mouseClick(point) {
    assert(point && Number.isFinite(point.x) && Number.isFinite(point.y), "No visible click target");
    await page.call("Input.dispatchMouseEvent", { type: "mousePressed", button: "left", clickCount: 1, ...point });
    await page.call("Input.dispatchMouseEvent", { type: "mouseReleased", button: "left", clickCount: 1, ...point });
  }
  return {
    evaluate,
    until: (expression, description, timeout) => waitFor(() => evaluate(expression), description, timeout),
    async click(selector) {
      const point = await evaluate(`(() => {
        const node = document.querySelector(${literal(selector)});
        if (!node || node.disabled) return null;
        node.scrollIntoView({block:"center", inline:"center", behavior:"instant"});
        const rect = node.getBoundingClientRect();
        const x = rect.x + rect.width / 2, y = rect.y + rect.height / 2;
        return node.contains(document.elementFromPoint(x,y)) ? {x,y} : null;
      })()`);
      await mouseClick(point);
    },
    async key(key, shift = false) {
      const code = key === "Tab" ? 9 : 27;
      const event = { key, code: key, windowsVirtualKeyCode: code, modifiers: shift ? 8 : 0 };
      await page.call("Input.dispatchKeyEvent", { type: "rawKeyDown", ...event });
      await page.call("Input.dispatchKeyEvent", { type: "keyUp", ...event });
    },
    async clickBackdrop() {
      const point = await evaluate(`(() => {
        const backdrop = document.querySelector(${literal(warning)}).parentElement;
        const r = backdrop.getBoundingClientRect();
        const candidates = [[r.left+5,r.top+5],[r.right-5,r.top+5],
          [r.left+5,r.bottom-5],[r.right-5,r.bottom-5]];
        const hit = candidates.find(([x,y]) => document.elementFromPoint(x,y) === backdrop);
        return hit ? {x:hit[0],y:hit[1]} : null;
      })()`);
      await mouseClick(point);
    },
  };
}

export async function exerciseWarnings(ui, assertInert) {
  await ui.until(`'__TAURI_INTERNALS__' in window && !!document.querySelector(${literal(add)})`,
    "real Tauri Add menu", 90_000);
  await ui.click(add);
  await ui.until("!!document.querySelector('.add-choice')", "Add choices");
  await ui.click(".add-choice");
  await ui.until(`!!document.querySelector(${literal(power)})`, "offline fixture in Add AI", 90_000);

  const results = [];
  async function openWarning() {
    await ui.click(power);
    await ui.until(`!!document.querySelector(${literal(warning)})`, "native low-memory warning");
    const report = await ui.evaluate(`document.querySelector(${literal(warning)}).textContent`);
    assert.match(report, /Start Memory fixture with low memory\?/);
    assert.match(report, /needs about [\d.]+ GB of free memory and [\d.]+ GB is free/);
    const [need, available] = report.match(/needs about ([\d.]+) GB of free memory and ([\d.]+) GB is free/).slice(1).map(Number);
    assert(need > available, "The native report does not show a real memory shortfall");
    assert.equal(await ui.evaluate("document.activeElement.textContent.trim()"), "Cancel");
    return { needGB: need, availableGB: available };
  }
  async function dismissed(attempt) {
    await ui.until(`!document.querySelector(${literal(warning)})
      && !!document.querySelector('#add-ai-title')
      && document.activeElement.matches(${literal(power)})
      && !document.activeElement.disabled
      && document.activeElement.getAttribute('aria-pressed') === 'false'`,
    "warning dismissed, parent retained and offline button focused");
    await assertInert(attempt);
  }

  results.push({ method: "Escape", ...await openWarning() });
  await ui.key("Tab");
  assert.equal(await ui.evaluate("document.activeElement.textContent.trim()"), "Start anyway");
  await ui.key("Tab");
  assert.equal(await ui.evaluate("document.activeElement.textContent.trim()"), "Cancel");
  await ui.key("Tab", true);
  assert.equal(await ui.evaluate("document.activeElement.textContent.trim()"), "Start anyway");
  await ui.key("Tab", true);
  assert.equal(await ui.evaluate("document.activeElement.textContent.trim()"), "Cancel");
  await ui.key("Escape");
  await dismissed(1);

  results.push({ method: "Cancel", ...await openWarning() });
  await ui.click(cancel);
  await dismissed(2);

  results.push({ method: "backdrop", ...await openWarning() });
  await ui.clickBackdrop();
  await dismissed(3);

  await ui.key("Escape");
  await ui.until(`!document.querySelector('#add-ai-title') && document.activeElement.matches(${literal(add)})`,
    "Add AI dismissed and Add menu button focused");
  return results;
}

const readLocalRows = `Array.from(document.querySelectorAll('.local-ai-order-row'), row => ({
  name: row.querySelector('strong').textContent,
  rank: Number(row.querySelector('.local-ai-rank').textContent.replace('Backup position ', '')),
  favorite: row.querySelector('.local-ai-star').getAttribute('aria-pressed') === 'true',
  state: row.querySelector('.local-ai-order-name small')?.textContent
}))`;

async function expectLocalRows(ui, names, favorite = null) {
  const expected = names.map((name, index) => ({
    name, rank: index + 1, favorite: name === favorite, state: "Off",
  }));
  await ui.until(`document.querySelector(${literal(fallbackDialog)})?.getAttribute('aria-busy') === 'false'
    && JSON.stringify(${readLocalRows}) === ${literal(JSON.stringify(expected))}`,
  "saved Local AI positions, favorite and power state", 30_000);
  assert.deepEqual(await ui.evaluate(readLocalRows), expected);
  return expected;
}

async function openLocalPreferences(ui) {
  await ui.until(`'__TAURI_INTERNALS__' in window && !!document.querySelector(${literal(fallbackTrigger + ":not(:disabled)")})`,
    "real Tauri Local AIs control", 90_000);
  await ui.click(fallbackTrigger);
}

async function closeLocalPreferences(ui) {
  await ui.click(fallbackDialog + " .row.end .btn.primary");
  await ui.until(`!document.querySelector(${literal(fallbackDialog)})
    && document.activeElement.matches(${literal(fallbackTrigger)})`, "closed Local AIs preferences");
}

const favoriteId = fallbackIds[2];
const favoriteName = fallbackNames[2];
const backupOrder = [fallbackIds[2], fallbackIds[1], fallbackIds[0]];
const backupNames = [fallbackNames[2], fallbackNames[1], fallbackNames[0]];

export async function exerciseLocalPreferences(ui, assertSaved) {
  await openLocalPreferences(ui);
  const initial = await expectLocalRows(ui, fallbackNames);
  await assertSaved(null, []);
  await ui.click('[aria-label="Favorite Fixture backup two"]');
  const starred = await expectLocalRows(ui, [favoriteName, fallbackNames[0], fallbackNames[1]], favoriteName);
  await assertSaved(favoriteId, []);
  await ui.click('[aria-label="Move Fixture backup one up"]');
  const reordered = await expectLocalRows(ui, backupNames, favoriteName);
  await assertSaved(favoriteId, backupOrder);
  await closeLocalPreferences(ui);
  await openLocalPreferences(ui);
  const reopened = await expectLocalRows(ui, backupNames, favoriteName);
  await assertSaved(favoriteId, backupOrder);
  await closeLocalPreferences(ui);
  return { initial, starred, reordered, reopened };
}

export async function verifyLocalPreferencesAfterRestart(ui, assertSaved) {
  await openLocalPreferences(ui);
  const restarted = await expectLocalRows(ui, backupNames, favoriteName);
  await assertSaved(favoriteId, backupOrder);
  await closeLocalPreferences(ui);
  return restarted;
}

async function absent(path) {
  try { await access(path); return false; }
  catch (error) { if (error.code === "ENOENT") return true; throw error; }
}

async function readFixtureCouncil(data, members, localJoined = members) {
  const settings = JSON.parse(await readFile(join(data, "council.json"), "utf8"));
  assert.deepEqual(settings.members, members);
  assert.deepEqual(settings.local_joined, localJoined);
  assert.equal(settings.auto_install_updates, false);
  assert.equal(settings.auto_continue, false);
  assert.equal(settings.auto_run_commands, false);
  return settings;
}

async function assertNoLaunch(marker, data, requests, attempt) {
  assert(await absent(marker), "The inert launcher ran without explicit approval");
  assert.equal(requests.length, attempt, "Expected precisely one native model preflight per attempt");
  assert(requests.every((request) => request === "GET /v1/models"), "Unexpected model request");
  await readFixtureCouncil(data, [], [fixtureId]);
}

async function assertFallbackSaved(data, requests, favorite, order) {
  assert.deepEqual(requests, [], "An offline fallback model was contacted");
  const settings = await readFixtureCouncil(data, fallbackIds);
  assert.equal(settings.local_ai_favorite ?? null, favorite, "Saved local favorite did not match the UI");
  assert.deepEqual(settings.local_ai_fallback_order ?? [], order, "Saved fallback order did not match the UI");
}

async function closeCandidate(child) {
  if (child.exitCode !== null) return;
  // Close the actual child Windows GUI in the usual way so its isolated crash guardian disarms.
  powershell(String.raw`
    $ErrorActionPreference = 'Stop'
    $candidate = Get-Process -Id ([int]$env:CONSILIUM_FIXTURE_PID)
    if (!$candidate.CloseMainWindow() -or !$candidate.WaitForExit(15000)) {
      throw 'Could not close the isolated candidate normally.'
    }
  `, { CONSILIUM_FIXTURE_PID: String(child.pid) });
  await waitFor(() => child.exitCode !== null, "candidate process exit");
  assert.equal(child.exitCode, 0, "Candidate exited unsuccessfully");
}

async function main() {
  const options = parseArguments(process.argv.slice(2));
  assertHostedRunner();
  const exe = await realpath(options.exe);
  assert((await stat(exe)).isFile() && exe.toLowerCase().endsWith(sep + "consilium.exe"), "Expected a real Consilium executable");
  assert(await absent(options.receipt), "Receipt path already exists");
  const executableHash = await sha256(exe);
  const root = await realpath(process.env.RUNNER_TEMP);
  const fixture = await mkdtemp(join(root, "consilium-ui-fixture-"));
  const fixturePath = await realpath(fixture);
  assert(relative(root, fixturePath).startsWith("consilium-ui-fixture-") && !relative(root, fixturePath).includes(sep),
    "Fixture is not a direct child of the hosted runner temp directory");
  const weights = join(fixturePath, "weights.sparse");
  const launcher = join(fixturePath, "inert.cmd");
  const marker = join(fixturePath, "launcher-called.txt");
  const data = join(fixturePath, "profile");
  const webview = join(fixturePath, "webview");
  let child, page, stub;
  let receipt;
  try {
    await mkdir(data);
    const requests = [];
    stub = createServer((request, response) => {
      requests.push(`${request.method} ${request.url}`);
      response.writeHead(503, { "Connection": "close" });
      response.end();
    });
    const modelPort = await listen(stub);
    const baseUrl = `http://127.0.0.1:${modelPort}/v1`;
    const lowMemory = options.testCase === "low-memory";
    const clipboard = options.testCase === "clipboard-image";
    const chat = clipboard ? await seedClipboardChat(data) : null;
    const length = lowMemory ? sparseLength(totalmem()) : 0;
    if (lowMemory) {
      assert(/^[A-Za-z0-9_:\\.\/-]+$/.test(weights), "Fixture path cannot safely be used in the native launcher parser");
      createSparseWeights(weights, length);
      // Even an unintended invocation would only create this marker and exit. It never loads weights.
      await writeFile(launcher, `@echo off\r\nrem --model ${weights}\r\n> "${marker}" echo called\r\nexit /b 99\r\n`, { flag: "wx" });
    }
    const { council, customAis } = clipboard ? {
      council: {
        members: [], local_joined: [], auto_install_updates: false, auto_update_agent_clis: false,
        auto_update_switchblade: false, auto_continue: false, auto_run_commands: false, auto_local_backup: false,
      },
      customAis: [],
    } : lowMemory ? fixtureSettings(baseUrl, launcher) : fallbackFixtureSettings(baseUrl);
    await writeFile(join(data, "council.json"), JSON.stringify(council));
    await writeFile(join(data, "custom-ais.json"), JSON.stringify(customAis));
    const cdpPort = clipboard ? null : await unusedPort();
    const env = {
      ...process.env, CONSILIUM_DATA: data, WEBVIEW2_USER_DATA_FOLDER: webview,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: clipboard ? "--force-renderer-accessibility"
        : `--remote-debugging-port=${cdpPort} --remote-debugging-address=127.0.0.1 --force-renderer-accessibility`,
      NO_PROXY: [process.env.NO_PROXY, "127.0.0.1", "localhost"].filter(Boolean).join(","),
    };
    delete env.WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER;
    let useAccessibility = clipboard;
    const drivers = [];
    async function start() {
      child = spawn(exe, [], { cwd: fixturePath, env, windowsHide: false, stdio: "ignore" });
      await new Promise((resolveSpawn, reject) => {
        child.once("spawn", resolveSpawn);
        child.once("error", reject);
      });
      if (!useAccessibility) {
        try {
          page = await attach(cdpPort, child);
        } catch (error) {
          if (child.exitCode !== null) throw error;
          console.log("CDP unavailable; continuing with native UI Automation:", error.message);
          console.log("Candidate WebView processes:", webviewProcessObservation(child, cdpPort));
          useAccessibility = true;
        }
      }
      drivers.push(useAccessibility ? "windows-uia" : "cdp");
    }
    async function stop() {
      assert.equal(child.exitCode, null, "Candidate exited before normal window close");
      page?.close();
      page = undefined;
      await closeCandidate(child);
      if (clipboard) return;
      await waitFor(async () => {
        try {
          await fetch(`http://127.0.0.1:${cdpPort}/json/list`, { signal: AbortSignal.timeout(500) });
          return false;
        } catch {
          return true;
        }
      }, "candidate WebView process exit");
    }
    await start();
    let evidence;
    if (clipboard) {
      evidence = await runNativeAccessibility("clipboard-image", child, exe, data, marker, fixturePath);
    } else if (lowMemory) {
      await assertNoLaunch(marker, data, requests, 0);
      const results = useAccessibility
        ? (await runNativeAccessibility("low-memory", child, exe, data, marker, fixturePath)).warnings
        : await exerciseWarnings(realUi(page), (attempt) => assertNoLaunch(marker, data, requests, attempt));
      await assertNoLaunch(marker, data, requests, 3);
      evidence = {
        sparse_weight_bytes: length, allocated_weight_bytes: 0, model_preflights: requests.length,
        launcher_invoked: false, keyboard_focus_and_dismissal: results,
      };
    } else {
      const assertSaved = (favorite, order) => assertFallbackSaved(data, requests, favorite, order);
      const results = useAccessibility
        ? await runNativeAccessibility("local-fallback", child, exe, data, marker, fixturePath)
        : await exerciseLocalPreferences(realUi(page), assertSaved);
      await assertSaved(favoriteId, backupOrder);
      await stop();
      await start();
      const restarted = useAccessibility
        ? (await runNativeAccessibility("local-fallback-restart", child, exe, data, marker, fixturePath)).restarted
        : await verifyLocalPreferencesAfterRestart(realUi(page), assertSaved);
      await assertSaved(favoriteId, backupOrder);
      evidence = { model_preflights: requests.length, preference_rows: { ...results, restarted } };
    }
    await stop();
    if (clipboard) {
      await readFixtureCouncil(data, []);
      evidence = await verifyClipboardChat(data, chat, evidence, process.env.CONSILIUM_DELAYED_CLIPBOARD);
    }
    assert.equal(await sha256(exe), executableHash, "Candidate executable changed during acceptance");
    receipt = {
      status: "passed", candidate_commit: options.commit, executable_sha256: executableHash,
      case: options.testCase, drivers, ...evidence,
    };
  } finally {
    page?.close();
    if (child && child.exitCode === null && child.pid) {
      try { await closeCandidate(child); }
      catch (error) {
        // The fixture remains for diagnosis on a failed hosted run; never blindly kill a
        // process or its guardian by image name.
        console.error("Isolated candidate cleanup failed:", error.message);
      }
    }
    await closeServer(stub);
    if (!child || child.exitCode !== null) {
      assert.equal(await realpath(fixture), fixturePath, "Fixture directory was replaced");
      await rm(fixturePath, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    }
  }
  await writeFile(options.receipt, JSON.stringify(receipt, null, 2) + "\n", { flag: "wx" });
  console.log("PASS: exact candidate native " + options.testCase);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().catch((error) => { console.error(error); process.exitCode = 1; });
}
