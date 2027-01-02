// Desktop half of the hosted installed edit trial. Only the app may execute the saved command.
import { strict as assert } from "node:assert";
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { existsSync, lstatSync, realpathSync, readdirSync, readFileSync } from "node:fs";
import { join, dirname, basename, toNamespacedPath } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

const hash = text => createHash("sha256").update(text).digest("hex");
const normalized = text => hash(text.replaceAll("\r\n", "\n"));
export const output = "Changed widget.ts at line 2. Check it: git diff -- widget.ts";
export const outcomes = ["I changed widget.ts at line 2.", "The edit to widget.ts succeeded."];

function check(ok, reason) {
  assert.ok(ok, reason);
}

// Validate the approved command independently of the subsequent inference.
export function verifyExecution({ earlier, rows, starts, receipt, original, edited, actual }) {
  const proposal = earlier.find(row => row.sender === "qwen" && row.kind === "message");
  check(proposal && JSON.stringify(earlier) === JSON.stringify(rows.slice(0, earlier.length)),
    "The original journal changed during approval.");
  const messages = rows.filter(row => row.kind === "message");
  const result = messages[2];
  check((messages.length === 3 || messages.length === 4) && messages[1].id === proposal.id &&
    rows.every((row, i) => row.seq === i + 1 && row.conversation === proposal.conversation &&
      !row.via && !row.source_event && ["message", "system", "seen"].includes(row.kind)) &&
    new Set(rows.map(row => row.id)).size === rows.length, "Unexpected desktop conversation or extra activity.");
  check(starts.length === 1 && starts[0].name === proposal.conversation + "_" + proposal.id + "_0" &&
    starts[0].body === "started", "Expected exactly one native start for the reviewed box.");
  const lines = result.text.split("\n");
  check(result.sender === "human" && result.trigger === proposal.id && result.to?.length === 1 &&
    result.to[0] === "qwen" && /^Ran command from Qwen's message \(exit 0, succeeded, \d+\.\d s\):$/i.test(lines[0]) &&
    lines.slice(1).join("\n") === ["\x60\x60\x60text", output, "\x60\x60\x60", "(command ref " + proposal.id + "#0)"].join("\n"),
  "Missing exact command result addressed to the proposing model.");
  check(actual === edited && original !== edited && receipt.path === hash("widget.ts") &&
    receipt.before === normalized(original) && receipt.after === normalized(edited),
  "Native edit receipt or exact result bytes differed.");
  return messages;
}

export function verifyApproved(proof) {
  const { reply } = proof;
  const [, , result, final] = verifyExecution(proof);
  check(final && final.sender === "qwen" && final.trigger === result.id && final.text === reply && outcomes.includes(reply),
    "Missing the local model's answer to the command result.");
}

function reader(path) {
  const s = lstatSync(path);
  check(s.isFile() && s.nlink === 1 && s.size > 0 && s.size <= 524288, "Unexpected desktop fixture file.");
  return readFileSync(path, "utf8");
}

function platform(binary, root, env) {
  const { GITHUB_ACTIONS, GITHUB_REPOSITORY, RUNNER_ENVIRONMENT, RUNNER_OS, RUNNER_TEMP,
    DISPLAY, XAUTHORITY, DBUS_SESSION_BUS_ADDRESS } = process.env;
  const temp = realpathSync(RUNNER_TEMP);
  check(GITHUB_ACTIONS === "true" && GITHUB_REPOSITORY === "Ag3nt47/consilium-ai" &&
    RUNNER_ENVIRONMENT === "github-hosted" && dirname(root) === temp && basename(root).startsWith("edit-proof-") &&
    env.CONSILIUM_DATA === join(root, "profile"), "Disposable GitHub-hosted runner required.");
  const launch = { ...env };
  let program, args;
  if (process.platform === "linux" && RUNNER_OS === "Linux") {
    check(binary === "/usr/bin/consilium" && DISPLAY && XAUTHORITY && DBUS_SESSION_BUS_ADDRESS &&
      process.getuid() !== 0, "Isolated Linux desktop missing.");
    Object.assign(launch, { DISPLAY, XAUTHORITY, DBUS_SESSION_BUS_ADDRESS, GTK_USE_PORTAL: "0",
      GSETTINGS_BACKEND: "memory", GDK_BACKEND: "x11", WEBKIT_DISABLE_COMPOSITING_MODE: "1",
      WEBKIT_DISABLE_DMABUF_RENDERER: "1", LIBGL_ALWAYS_SOFTWARE: "1", LP_NUM_THREADS: "1" });
    program = "/usr/bin/python3";
    args = ["-I", "-u", join(import.meta.dirname, "local-edit-approval.py")];
  } else if (process.platform === "win32" && RUNNER_OS === "Windows") {
    launch.PATH += ";" + join(env.SystemRoot, "System32", "WindowsPowerShell", "v1.0");
    launch.WEBVIEW2_USER_DATA_FOLDER = join(root, "webview");
    launch.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--force-renderer-accessibility";
    program = join(env.ProgramFiles, "PowerShell", "7", "pwsh.exe");
    args = ["-NoProfile", "-NonInteractive", "-File", join(import.meta.dirname, "local-edit-approval.ps1")];
  } else {
    check(process.platform === "darwin" && RUNNER_OS === "macOS", "Unexpected desktop platform.");
    program = join(temp, "local-edit-approval");
    args = [];
  }
  const driverEnv = { ...launch, GITHUB_ACTIONS, GITHUB_REPOSITORY, RUNNER_ENVIRONMENT, RUNNER_OS, RUNNER_TEMP: temp };
  return { launch, driverEnv, program, args };
}

export async function reviewAndApprove({ binary, root, env, earlier, original, edited, tool, state }) {
  const { launch, driverEnv, program, args } = platform(binary, root, env);
  const proposal = earlier.find(row => row.sender === "qwen" && row.kind === "message");
  const { conversation, id } = proposal;
  const project = join(root, "project"), data = env.CONSILIUM_DATA;
  check([conversation, id].every(value => /^[a-f0-9-]{36}$/.test(value)) &&
    /^[a-zA-Z0-9_.:/\\ -]+$/.test(tool), "Unexpected message identity or editor path.");
  const chats = join(data, "conversations"), started = join(data, "run-started");
  const receipts = join(chats, conversation + ".files", "repair-receipts");
  const target = join(project, "widget.ts");
  const helper = hash(reader(tool));
  const journal = () => reader(join(chats, conversation + ".jsonl")).trimEnd().split("\n").map(line => JSON.parse(line));
  const settings = () => {
    const workspace = JSON.parse(reader(join(chats, conversation + ".json"))).workspace;
    check(toNamespacedPath(workspace) === toNamespacedPath(project) &&
      JSON.parse(reader(join(data, "council.json"))).auto_run_commands === false &&
      !existsSync(join(chats, "auto-run.json")) && hash(reader(tool)) === helper &&
      realpathSync(project) === project && realpathSync(target) === target && realpathSync(tool) === tool,
    "Fixture workspace, editor or approval policy changed.");
  };
  const unchanged = () => {
    settings();
    check(!state.failures && !state.receiptCalls && reader(target) === original &&
      (!existsSync(started) || !readdirSync(started).length) &&
      (!existsSync(receipts) || !readdirSync(receipts).length) &&
      JSON.stringify(journal().filter(row => row.kind === "message")) ===
        JSON.stringify(earlier.filter(row => row.kind === "message")), "The command changed or started before approval.");
  };
  unchanged();
  const primary = state.primary;
  const app = spawn(binary, [], { cwd: root, env: launch, stdio: "ignore" });
  await once(app, "spawn");
  const alive = () => app.exitCode === null && app.signalCode === null;
  const interact = async stage => {
    check(alive(), "Installed app exited before " + stage);
    const driver = spawn(program, [...args, String(app.pid), binary, stage], {
      cwd: root, stdio: "inherit", windowsHide: true, timeout: 160000,
      env: { ...driverEnv, REVIEW_EVENT: id, REVIEW_DIGEST: hash(original),
        REVIEW_CHANGE: edited.split("\r\n")[1] },
    });
    const [code, signal] = await once(driver, "exit");
    check(code === 0 && signal === null, "Desktop review failed at " + stage);
  };
  const evidence = () => {
    settings();
    const files = readdirSync(receipts);
    check(files.length === 1 && /^[a-f0-9]{64}$/.test(files[0]), "Expected one native repair receipt.");
    return { earlier, rows: journal(), reply: state.receipt, original, edited, actual: reader(target),
      starts: readdirSync(started).map(name => ({ name, body: reader(join(started, name)) })),
      receipt: JSON.parse(reader(join(receipts, files[0]))) };
  };
  const verify = () => {
    check(state.edits === 1 && state.receiptCalls === 1 && state.primary === primary && !state.failures, "Unexpected model calls.");
    verifyApproved(evidence());
  };
  try {
    await interact("review");
    unchanged();
    check(journal().slice(earlier.length).some(row => row.kind === "system" && row.sender === "consilium" &&
      row.text.startsWith("Local model Qwen is ON.")), "Missing desktop model activation.");
    console.log("Desktop activated Qwen and reviewed the bound edit. Source untouched, automatic approval off, no starts.");
    state.readyForReceipt = true;
    await interact("run");
    const limit = Date.now() + 165000;
    while (!journal().some(row => row.kind === "message" && row.trigger === id)) {
      check(alive() && !state.failures && Date.now() < limit, "Missing native command result.");
      await delay(250);
    }
    verifyExecution(evidence());
    console.log("One native start, exit 0 addressed to Qwen, exact before/after hashes. Edited SHA256", hash(edited));
    while (!state.receipt || !journal().some(row => row.kind === "message" && row.text === state.receipt)) {
      check(alive() && !state.failures && Date.now() < limit, "Missing Qwen response to the approved command.");
      await delay(250);
    }
    verify();
    const closed = once(app, "exit");
    await interact("close");
    const [code, signal] = await Promise.race([closed, delay(25000, [null, null], { ref: false })]);
    check(code === 0 && signal === null, "The installed app did not close normally.");
    verify();
    console.log("Verified one Run once, one native start, one exit 0 result, matching before/after hashes,",
      "Qwen receipt reply and empty inbox. Edited SHA256", hash(edited));
  } catch (error) {
    // Never print the transcript, paths or an accessibility tree on failure.
    try {
      console.log("Desktop evidence", { starts: existsSync(started) ? readdirSync(started).length : 0,
        receipts: existsSync(receipts) ? readdirSync(receipts).length : 0, changed: reader(target) === edited,
        messages: journal().filter(row => row.kind === "message").length, receiptCalls: state.receiptCalls,
        providerFailures: state.failures });
    } catch {
      console.warn("Desktop evidence unavailable during cleanup.");
    }
    throw error;
  } finally {
    if (alive()) {
      // The failed trial still owns this process. Let Windows release its profile
      // handles before deleting the fixture. Preserve the initial driver failure.
      try {
        const closed = once(app, "exit");
        app.kill();
        await Promise.race([closed, delay(5000, null, { ref: false })]);
      } catch {
        console.warn("Desktop cleanup could not confirm exit.");
      }
    }
  }
}
