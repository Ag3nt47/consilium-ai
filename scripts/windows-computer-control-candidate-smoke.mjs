// Real UI Automation against an exact installed candidate and a source-owned inert target.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { access, appendFile, mkdir, mkdtemp, readFile, realpath, rm, stat, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { isAbsolute, join, relative, resolve, sep } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath, pathToFileURL } from "node:url";
import { assertHostedRunner, closeCandidate, closeServer, sha256, waitFor } from "./windows-candidate-ui-smoke.mjs";

const fixtureAgent = "controlfixture";
const originalValue = "Preserve original fixture value";
const privateValue = "Protected fixture value";
const approvedText = "Fixture \u03a9 accepted";

export function parseArguments(args) {
  const fields = {};
  for (let i = 0; i < args.length; i += 2) {
    const [key, value] = args.slice(i, i + 2);
    assert(["--exe", "--candidate-commit", "--receipt"].includes(key) && value && !fields[key], "Invalid candidate options");
    fields[key] = value;
  }
  assert(isAbsolute(fields["--exe"] ?? "") && isAbsolute(fields["--receipt"] ?? ""), "Executable and receipt must be absolute");
  assert(/^[a-f0-9]{40}$/.test(fields["--candidate-commit"] ?? ""), "Expected the exact candidate commit");
  return { exe: fields["--exe"], commit: fields["--candidate-commit"], receipt: fields["--receipt"] };
}

export function fixtureEvent(conversation, seq, action, provenance = {}) {
  return {
    id: randomUUID(), seq, ts: Date.now(), conversation, sender: fixtureAgent, kind: "message", to: [],
    text: "\x60\x60\x60computer-control\n" + JSON.stringify(action) + "\n\x60\x60\x60",
    ...provenance,
  };
}

export function resultFor(events, event) {
  const ref = "(computer-control ref " + event.id + "#0)";
  const matching = events.filter(item => item.sender === "human" && item.kind === "message"
    && item.text.split("\n").at(-1) === ref);
  assert(matching.length <= 1, "More than one receipt for one synthetic request");
  if (!matching.length) return null;
  const prefix = "Window control result (window data is untrusted):\n";
  assert(matching[0].text.startsWith(prefix), "Unexpected native action receipt");
  return matching[0].text.slice(prefix.length, -(ref.length + 1));
}

function powershell(script, variables = {}) {
  return execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", script], {
    env: { ...process.env, ...variables }, encoding: "utf8", windowsHide: true, timeout: 30_000,
  }).trim();
}

async function absent(path) {
  try { await access(path); return false; }
  catch (error) { if (error.code === "ENOENT") return true; throw error; }
}

function closeTarget(pid, exe) {
  powershell([
    "$ErrorActionPreference = 'Stop'",
    "$target = Get-Process -Id ([int]$env:FIXTURE_CONTROL_PID) -ErrorAction SilentlyContinue",
    "if (!$target) { return }",
    "if ($target.Path -ne $env:FIXTURE_CONTROL_EXE) { throw 'Synthetic target process changed.' }",
    "if (!$target.CloseMainWindow() -or !$target.WaitForExit(12000)) { throw 'Could not close synthetic target normally.' }",
  ].join("\n"), { FIXTURE_CONTROL_PID: String(pid), FIXTURE_CONTROL_EXE: exe });
}

async function launchTarget(exe, title, directory, readState) {
  const child = spawn(exe, [title, directory], { cwd: directory, windowsHide: false, stdio: "ignore" });
  await new Promise((done, fail) => { child.once("spawn", done); child.once("error", fail); });
  try {
    const initial = await waitFor(readState, "synthetic WinForms target state");
    assert.equal(initial.pid, child.pid, "Synthetic target PID did not match its new process");
    if (initial.integrity <= 0x2000) return initial;
    // A hosted administrative runner may inherit high integrity. Try the ordinary desktop
    // shell path once. Never change token/desktop policy or bypass the production picker.
    closeTarget(child.pid, exe);
    await waitFor(() => child.exitCode !== null, "elevated fixture process exit");
    await rm(join(directory, "target-state.json"));
    powershell([
      "$ErrorActionPreference = 'Stop'",
      "$directory = $env:FIXTURE_CONTROL_DIRECTORY",
      "$title = $env:FIXTURE_CONTROL_TITLE",
      "$file = $env:FIXTURE_CONTROL_EXE",
      "if (\"$directory$title$file\" -match '[\"\\r\\n]') { throw 'Invalid synthetic fixture argument.' }",
      "$shell = New-Object -ComObject Shell.Application",
      "$shell.ShellExecute($file, ('\"{0}\" \"{1}\"' -f $title,$directory), $directory, 'open', 1)",
    ].join("\n"), { FIXTURE_CONTROL_DIRECTORY: directory, FIXTURE_CONTROL_TITLE: title, FIXTURE_CONTROL_EXE: exe });
    const ordinary = await waitFor(readState, "desktop shell synthetic target state");
    try {
      powershell([
        "$ErrorActionPreference = 'Stop'",
        "$target = Get-Process -Id ([int]$env:FIXTURE_CONTROL_PID)",
        "if ($target.Path -ne $env:FIXTURE_CONTROL_EXE) { throw 'Shell target executable did not match.' }",
      ].join("\n"), { FIXTURE_CONTROL_PID: String(ordinary.pid), FIXTURE_CONTROL_EXE: exe });
      assert(ordinary.integrity <= 0x2000,
        "Hosted desktop cannot furnish an ordinary-integrity fixture; elevated target is intentionally excluded.");
      return ordinary;
    } catch (error) {
      closeTarget(ordinary.pid, exe);
      throw error;
    }
  } catch (error) {
    if (child.exitCode === null) closeTarget(child.pid, exe);
    throw error;
  }
}

function checkState(state, expected = {}) {
  assert.deepEqual(
    { pressed: state.pressed, duplicates: state.duplicates, stale: state.stale,
      empty: state.empty, existing: state.existing, password: state.password },
    { pressed: 0, duplicates: 0, stale: 0, empty: "", existing: originalValue, password: privateValue, ...expected },
    "The synthetic target had an unexpected action or edit");
}

export function checkObservation(result, title) {
  const observed = JSON.parse(result);
  assert.equal(observed.app.toLowerCase(), "control-fixture.exe");
  assert.equal(observed.window, title);
  assert.equal(observed.complete, true, "The accessibility scan did not finish");
  assert(Array.isArray(observed.controls));
  for (const entry of observed.controls) {
    assert.deepEqual(Object.keys(entry).sort(), ["name", "press", "type_text"], "Observe returned data beyond names and supported actions");
    assert(typeof entry.name === "string" && typeof entry.press === "boolean" && typeof entry.type_text === "boolean");
  }
  assert(observed.controls.some(c => c.name === "Approved action" && c.press));
  assert(observed.controls.some(c => c.name === "Empty field" && c.type_text));
  assert(observed.controls.some(c => c.name === "Existing field" && c.type_text));
  assert.equal(observed.controls.filter(c => c.name === "Duplicate action" && c.press).length, 2);
  assert(!observed.controls.some(c => c.name === "Password field"), "Observe disclosed the password field");
  assert(!result.includes(originalValue) && !result.includes(privateValue), "Observe disclosed synthetic field contents");
  return observed.controls;
}

async function main() {
  const options = parseArguments(process.argv.slice(2));
  assertHostedRunner();
  const exe = await realpath(options.exe);
  assert((await stat(exe)).isFile() && exe.toLowerCase().endsWith(sep + "consilium.exe"), "Expected an installed candidate");
  assert(await absent(options.receipt), "Receipt path already exists");
  const executableHash = await sha256(exe);
  const hostedTemp = await realpath(process.env.RUNNER_TEMP);
  const fixture = await mkdtemp(join(hostedTemp, "consilium-control-fixture-"));
  const directory = await realpath(fixture);
  const fixtureName = relative(hostedTemp, directory);
  assert(fixtureName.startsWith("consilium-control-fixture-") && !fixtureName.includes(sep), "Fixture escaped hosted temp");
  const profile = join(directory, "profile");
  const webview = join(directory, "webview");
  const targetExe = join(directory, "control-fixture.exe");
  const targetTitle = "Synthetic window control " + randomUUID().slice(0, 8);
  const targetStateFile = join(directory, "target-state.json");
  const conversation = randomUUID();
  const conversations = join(profile, "conversations");
  const log = join(conversations, conversation + ".jsonl");
  const settings = join(profile, "council.json");
  const nativeScript = fileURLToPath(new URL("./windows-computer-control-ui.ps1", import.meta.url));
  let target, child, stub, receipt;
  const evidence = {};
  const requests = [];

  const readState = async () => {
    try { return JSON.parse(await readFile(targetStateFile, "utf8")); }
    catch (error) { if (error.code === "ENOENT" || error instanceof SyntaxError) return null; throw error; }
  };
  const currentState = () => waitFor(readState, "synthetic target state");
  const journal = async () => (await readFile(log, "utf8")).trim().split("\n").map(line => JSON.parse(line));
  const marker = event => join(profile, "computer-control-started", conversation + "_" + event.id + "_0");
  const targetLabel = () => "control-fixture.exe - " + targetTitle + " (PID " + target.pid + ")";

  function native(action, event, preview = "Read the selected window title") {
    const args = [
      "-NoProfile", "-NonInteractive", "-STA", "-File", nativeScript,
      "-Action", action, "-CandidatePid", String(child.pid), "-Exe", exe,
      "-TargetLabel", targetLabel(),
    ];
    if (event) args.push("-Reason", JSON.parse(event.text.split("\n")[1]).reason, "-Preview", preview);
    return JSON.parse(execFileSync("powershell.exe", args, { encoding: "utf8", windowsHide: true, timeout: 110_000 }).trim());
  }

  async function send(action, provenance) {
    const events = await journal();
    const event = fixtureEvent(conversation, Math.max(...events.map(item => item.seq)) + 1, action, provenance);
    await appendFile(log, JSON.stringify(event) + "\n");
    return event;
  }

  const result = event => waitFor(async () => resultFor(await journal(), event), "exact native action receipt", 30_000);
  async function noAction(event, reason) {
    const rendered = native("Inspect", event);
    await delay(3000);
    assert.equal(native("Probe").phase, "none", reason + ": unexpected native approval");
    assert(await absent(marker(event)), reason + ": one-shot receipt marker appeared");
    assert.equal(resultFor(await journal(), event), null, reason + ": action receipt appeared");
    return rendered;
  }

  async function review(event, preview, choice = "Confirm", beforeConfirmation) {
    assert(await absent(marker(event)), "Request was already started before the human clicked");
    native("Open", event, preview);
    const picker = native("Select", event, preview);
    let final = null;
    if (choice) {
      if (beforeConfirmation) {
        await waitFor(() => native("Probe").phase === "confirm", "open final native approval");
        await beforeConfirmation();
      }
      final = native(choice, event, preview);
    }
    const output = await result(event);
    assert.equal(native("Probe").phase, "none", "Native dialog lingered after terminal receipt");
    assert.equal(await readFile(marker(event), "utf8"), "started");
    await waitFor(() => native("Inspect", event).all_choices === 0, "reviewed box becoming non-actionable", 20_000);
    return { output, picker, final };
  }

  async function start() {
    const env = {
      ...process.env, CONSILIUM_DATA: profile, WEBVIEW2_USER_DATA_FOLDER: webview,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--force-renderer-accessibility",
      NO_PROXY: [process.env.NO_PROXY, "127.0.0.1", "localhost"].filter(Boolean).join(","),
    };
    delete env.WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER;
    child = spawn(exe, [], { cwd: directory, stdio: "ignore", windowsHide: false, env });
    await new Promise((done, fail) => { child.once("spawn", done); child.once("error", fail); });
  }

  async function stop() {
    await closeCandidate(child);
    child = undefined;
  }

  try {
    await mkdir(conversations, { recursive: true });
    const compiler = join(process.env.SystemRoot, "Microsoft.NET", "Framework64", "v4.0.30319", "csc.exe");
    execFileSync(compiler, ["/nologo", "/target:winexe", "/out:" + targetExe, "/reference:System.Windows.Forms.dll",
      "/reference:System.Drawing.dll", "/reference:System.Web.Extensions.dll",
      fileURLToPath(new URL("./windows-computer-control-fixture.cs", import.meta.url))],
    { windowsHide: true, stdio: "inherit", timeout: 30_000 });
    target = await launchTarget(targetExe, targetTitle, directory, readState);
    checkState(target);
    stub = createServer((request, response) => {
      requests.push(request.url);
      response.writeHead(503, { Connection: "close" });
      response.end();
    });
    await new Promise((done, fail) => { stub.once("error", fail); stub.listen(0, "127.0.0.1", done); });
    await writeFile(join(profile, "custom-ais.json"), JSON.stringify([{
      id: fixtureAgent, name: "Synthetic window agent", base_url: "http://127.0.0.1:" + stub.address().port + "/v1",
      model: "fixture", local: true, host: "local",
    }]));
    await writeFile(settings, JSON.stringify({
      members: [fixtureAgent], local_joined: [fixtureAgent], auto_run_commands: false,
      auto_continue: false, auto_install_updates: false,
    }));
    await writeFile(join(conversations, "auto-run.json"), JSON.stringify([conversation]));
    const ready = fixtureEvent(conversation, 1, { action: "observe", reason: "Synthetic acceptance is ready" }, { sender: "consilium" });
    await writeFile(join(conversations, conversation + ".json"), JSON.stringify({
      id: conversation, title: "Synthetic control acceptance", created: ready.ts, updated: ready.ts, workspace: null,
    }));
    await writeFile(log, JSON.stringify(ready) + "\n");
    await start();
    assert.equal(native("Inspect", ready).choices, 0, "Fixture initialization should have no actionable AI card");
    await waitFor(() => native("Inspect", ready).auto_run_on, "candidate's chat Auto-run on indicator");
    // Actual chat Auto-run is on. The journal watcher receives a freshly authored AI request.
    const cancel = await send({ action: "press", control: "Approved action", reason: "Synthetic Cancel and Auto-run check" });
    const autorun = await noAction(cancel, "Chat Auto-run");
    assert.equal(autorun.choices, 1, "Auto-run card must still require a human");
    assert.equal(autorun.auto_run_on, true, "Chat Auto-run must be visibly enabled");
    checkState(await currentState());
    evidence.auto_run_inert = true;
    // Prevent any follow-up model replies before accepting the native one-shot actions.
    await stop();
    const council = JSON.parse(await readFile(settings, "utf8"));
    await writeFile(settings, JSON.stringify({ ...council, members: [] }));
    await start();
    const cancelled = await review(cancel, "Press the exact accessible control: Approved action", "Dismiss");
    assert.equal(cancelled.output, "Window control canceled. No action ran.");
    checkState(await currentState());
    evidence.cancel = cancelled;

    const observe = await send({ action: "observe", reason: "Synthetic Observe names only" });
    const observed = await review(observe, "Read the selected window title");
    evidence.observe = {
      picker: observed.picker, final: observed.final, controls: checkObservation(observed.output, targetTitle),
    };
    checkState(await currentState());

    const press = await send({ action: "press", control: "Approved action", reason: "Synthetic unique button press" });
    const pressed = await review(press, "Press the exact accessible control: Approved action");
    assert.equal(pressed.output, "Pressed the approved control.");
    await waitFor(async () => (await currentState()).pressed === 1, "synthetic approved button marker");
    checkState(await currentState(), { pressed: 1 });
    evidence.press = pressed;

    const type = await send({ action: "type_text", control: "Empty field", text: approvedText, reason: "Synthetic empty edit" });
    const entered = await review(type, approvedText);
    assert.equal(entered.output, "Entered text in the approved empty edit.");
    await waitFor(async () => (await currentState()).empty === approvedText, "exact synthetic typed text");
    const expected = { pressed: 1, empty: approvedText };
    checkState(await currentState(), expected);
    evidence.type_text = entered;

    const filled = await send({ action: "type_text", control: "Existing field", text: "Must not replace", reason: "Synthetic existing edit refusal" });
    const overwrite = await review(filled, "Must not replace");
    assert.equal(overwrite.output, "The approved edit is not empty. No text was entered.");
    checkState(await currentState(), expected);
    evidence.existing_edit = overwrite;

    const duplicate = await send({ action: "press", control: "Duplicate action", reason: "Synthetic duplicate refusal" });
    const ambiguous = await review(duplicate, "Press the exact accessible control: Duplicate action", null);
    assert.match(ambiguous.output, /did not contain one unambiguous matching control/);
    checkState(await currentState(), expected);
    evidence.duplicate = ambiguous;

    const password = await send({ action: "type_text", control: "Password field", text: "Must not enter", reason: "Synthetic password refusal" });
    const protectedEdit = await review(password, "Must not enter", null);
    assert.match(protectedEdit.output, /did not contain one unambiguous matching control/);
    assert(!protectedEdit.output.includes(privateValue));
    checkState(await currentState(), expected);
    evidence.password = protectedEdit;

    const stale = await send({ action: "press", control: "Stale action", reason: "Synthetic changed window while approval is open" });
    const changed = await review(stale, "Press the exact accessible control: Stale action", "Confirm", async () => {
      await waitFor(() => native("Probe").phase === "confirm", "open final native approval");
      await writeFile(join(directory, "rename.request"), "", { flag: "wx" });
      await waitFor(async () => (await currentState()).title === targetTitle + " changed", "synthetic window title changed");
    });
    assert.equal(changed.output, "The selected window changed or closed. No action ran.");
    checkState(await currentState(), expected);
    evidence.changed_window = changed;

    for (const [name, provenance] of Object.entries({
      signal: { via: "Signal" },
      peer: { source_event: "ev:synthetic-peer/" + randomUUID() },
    })) {
      const remote = await send({
        action: "press", control: "Approved action", reason: "Synthetic " + name + " provenance has no native approval",
      }, provenance);
      assert.equal((await noAction(remote, name + " provenance")).all_choices, 0);
      checkState(await currentState(), expected);
      evidence[name + "_inert"] = true;
    }
    assert.equal(resultFor(await journal(), press), pressed.output, "The single press receipt changed or was duplicated");
    const beforeRestart = await currentState();
    await stop();
    await start();
    // The original press card must still be inert after replacing the candidate process.
    assert.equal(native("Inspect", press).all_choices, 0);
    assert.equal(native("Probe").phase, "none");
    assert.equal(await readFile(marker(press), "utf8"), "started");
    assert.equal(resultFor(await journal(), press), pressed.output);
    assert.deepEqual(await currentState(), beforeRestart);
    checkState(await currentState(), expected);
    evidence.one_shot_persisted = true;
    await stop();
    assert(!requests.some(path => path.includes("/chat/completions")), "Synthetic fixture contacted a model for a reply");
    assert.equal(await sha256(exe), executableHash, "The verified candidate changed during acceptance");
    receipt = {
      status: "passed", case: "computer-control", candidate_commit: options.commit, executable_sha256: executableHash,
      driver: "windows-uia", fixture_integrity: target.integrity, fixture_title: targetTitle, fixture_pid: target.pid, evidence,
    };
  } finally {
    if (child && child.exitCode === null) {
      try { native("Cleanup"); await closeCandidate(child); }
      catch (error) { console.error("Isolated candidate cleanup failed:", error.message); }
    }
    if (target) {
      try { closeTarget(target.pid, targetExe); target = undefined; }
      catch (error) { console.error("Synthetic target cleanup failed:", error.message); }
    }
    await closeServer(stub);
    // Retain failed hosted fixtures for runner diagnosis, especially if shell startup failed
    // before the exact target PID became known. Never remove an unverified running target.
    if (receipt && (!child || child.exitCode !== null) && !target) {
      assert.equal(await realpath(fixture), directory, "Hosted fixture directory changed");
      await rm(directory, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    }
  }
  await writeFile(options.receipt, JSON.stringify(receipt, null, 2) + "\n", { flag: "wx" });
  console.log("PASS: exact candidate native computer-control acceptance");
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().catch(error => { console.error(error); process.exitCode = 1; });
}
