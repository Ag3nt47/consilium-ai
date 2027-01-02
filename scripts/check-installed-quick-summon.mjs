// Run on a fresh Xvfb display with a window manager, never on a personal desktop.
// The only client at startup should be the window manager. All text is synthetic.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { isAbsolute, join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { fingerprint, pageFingerprint } from "./backend-fingerprint.mjs";

const [binary, mode, variant, ...extra] = process.argv.slice(2);
assert.ok(!extra.length && [undefined, "--default", "--local-ui"].includes(variant),
  "Choose --default or use --local-ui only with a trusted fresh production build");
const candidate = variant === "--local-ui";
const floating = variant !== "--default";
const { DISPLAY, XAUTHORITY } = process.env;
assert.ok(process.platform === "linux" && isAbsolute(binary || "") && mode === "--isolated-x11" &&
  DISPLAY && XAUTHORITY, "Pass /absolute/path/to/consilium --isolated-x11 on a disposable Xvfb display");
process.umask(0o077);
const run = (name, ...args) => execFileSync(name, args, { encoding: "utf8", timeout: 8000 }).trim();
const x = (...args) => run("xdotool", ...args.map(String));
assert.match(run("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"), /window id # 0x[1-9a-f]/i, "Start a window manager");
assert.doesNotMatch(run("xprop", "-root", "_NET_CLIENT_LIST"), /0x[0-9a-f]+/i, "Use an empty display");
const root = mkdtempSync(join(tmpdir(), "consilium-summon-"));
const children = [];
const dir = name => {
  const path = join(root, name);
  mkdirSync(path, { recursive: true });
  return path;
};
const data = dir("profile");
const env = {
  HOME: dir("home"), PATH: "/usr/bin:/bin", LANG: "C.UTF-8", DISPLAY, XAUTHORITY, GDK_BACKEND: "x11",
  XDG_CONFIG_HOME: dir("config"), XDG_CACHE_HOME: dir("cache"), XDG_RUNTIME_DIR: dir("runtime"),
  XDG_DATA_HOME: dir("data"), XDG_STATE_HOME: dir("state"), TMPDIR: dir("temp"),
  CONSILIUM_DATA: data, CONSILIUM_SKILLS_DIR: join(data, "skills"),
  NO_AT_BRIDGE: "1", WEBKIT_DISABLE_DMABUF_RENDERER: "1", WEBKIT_DISABLE_COMPOSITING_MODE: "1",
  LIBGL_ALWAYS_SOFTWARE: "1", LP_NUM_THREADS: "1",
  http_proxy: "http://127.0.0.1:1", https_proxy: "http://127.0.0.1:1",
};
const options = { env, cwd: root };
function start(file, ...args) {
  const child = spawn(file, args, { ...options, stdio: "ignore" });
  children.push(child);
  return child;
}
const alive = child => child.exitCode === null && !child.signalCode;
let app, main;
async function until(label, test, timeout = 12_000) {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    if (test()) return;
    if (!alive(app)) throw Error("App exited while waiting for " + label);
    await delay(150);
  }
  throw Error("Timed out waiting for " + label);
}
function windowNamed(pattern) {
  try {
    const ids = x("search", "--onlyvisible", "--name", pattern).split("\n");
    assert.equal(ids.length, 1, "Expected exactly one " + pattern + " window");
    return ids[0];
  } catch (error) {
    if (error.status === 1) return null;
    throw error;
  }
}
function owned(id) {
  assert.equal(x("getwindowpid", id), String(app.pid));
  assert.equal(x("getactivewindow"), id, "The expected Consilium window must own focus");
}
const key = (...keys) => x("key", "--delay", 55, ...keys);
const click = (a, b) => {
  owned(main);
  x("mousemove", "--window", main, a, b, "click", 1);
};
const gtk = `
import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, Gdk, GdkPixbuf
clip = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
`;
// A fresh owner before every copy prevents a stale clipboard from passing a check.
async function clipboardOwner(body) {
  const owner = spawn("/usr/bin/python3", ["-c", gtk + body + '\nprint("ready", flush=True)\nGtk.main()'],
    { ...options, stdio: ["ignore", "pipe", "ignore"] });
  children.push(owner);
  const [ready] = await once(owner.stdout, "data", { signal: AbortSignal.timeout(5000) });
  assert.equal(ready.toString().trim(), "ready");
  return owner;
}
async function copied(id, matches, message) {
  const marker = await clipboardOwner('clip.set_text("fixture marker", -1)');
  try {
    owned(id);
    key("ctrl+a", "ctrl+c");
    await until(message, () => {
      const value = execFileSync("/usr/bin/python3", ["-c", gtk + 'print(clip.wait_for_text() or "", end="")'],
        { ...options, encoding: "utf8", timeout: 3000 });
      return matches(value);
    }, 5500);
    owned(id);
    key("Right");
  } finally { marker.kill(); }
}
async function draft(expected) {
  click(450, 765);
  await delay(300);
  await copied(main, text => text === expected, "exact composer contents");
}
const quick = () => windowNamed("Consilium .* Quick prompt");
async function summon() {
  key("ctrl+alt+space");
  await until("focused floating editor", () => quick() && x("getactivewindow") === quick());
  const id = quick();
  owned(id);
  await delay(900);
  return id;
}
const type = text => x("type", "--delay", 45, text);
const original = "Alder draft";
const note = "Cedar\nBirch";

try {
  // Seed only the application preferences in the new private WebKitGTK profile.
  // No existing settings, webview code, event callbacks or receipt IDs are changed.
  const storage = dir("data/io.github.ag3nt47.consilium/localstorage");
  const db = new DatabaseSync(join(storage, "tauri_localhost_0.localstorage"));
  db.exec("CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL ON CONFLICT FAIL)");
  db.prepare("INSERT INTO ItemTable VALUES(?, ?)").run("consilium.prefs", Buffer.from(JSON.stringify({
    autoUpdate: false, autoApplyUi: false, bingWallpaper: false, effects: false, floatingPrompt: floating,
  }), "utf16le"));
  db.close();
  writeFileSync(join(data, "council.json"), JSON.stringify({ members: [], auto_install_updates: false,
    auto_update_agent_clis: false, auto_continue: false, auto_run_commands: false, auto_local_backup: false }));
  const cli = (...args) => execFileSync(binary, args, { ...options, timeout: 15_000, encoding: "utf8" });
  console.log(cli("--version").trim());
  cli("new", "Quick summon fixture", "--folder", dir("project"));
  // Exercise this checkout's screen-only fix against the real engine. The native
  // live UI loader rejects incompatible builds and rolls back unconfirmed pages.
  const live = join(data, "ui", "live");
  if (candidate) {
    const dist = fileURLToPath(new URL("../dist/", import.meta.url));
    cpSync(dist, live, { recursive: true });
    const manifest = { version: "quick-summon-trial", backend: fingerprint(), page: pageFingerprint(live) };
    writeFileSync(join(live, "ui.json"), JSON.stringify(manifest));
    console.log("Private trial UI", manifest);
  }
  app = start(binary);
  await until("main window", () => (main = windowNamed("^Consilium$")), 25_000);
  owned(main);
  assert.match(x("getwindowgeometry", main), /Geometry: 1240x820\b/);
  const chats = join(data, "conversations");
  const logs = () => readdirSync(chats).filter(file => file.endsWith(".jsonl"));
  await until("chat journal", () => logs().length > 0, 45_000);
  const originalLogs = logs();
  assert.equal(originalLogs.length, 1, "Expected one disposable chat");
  const events = () => {
    assert.deepEqual(logs(), originalLogs, "The original chat must stay selected");
    const rows = readFileSync(join(chats, originalLogs[0]), "utf8").split("\n").filter(Boolean).map(line => JSON.parse(line));
    assert.ok(rows.every(row => row.conversation === originalLogs[0].slice(0, -6)), "Unexpected chat identity");
    return rows;
  };
  await until("startup check", () => events().some(e => e.kind === "system" && /startup check/i.test(e.text)), 45_000);
  if (candidate) assert.equal(readFileSync(join(data, "ui/backend.txt"), "utf8"), fingerprint());
  await delay(1200);
  click(410, 755);
  await delay(400);
  type(original);
  await delay(800);
  await draft(original);
  const picture = await clipboardOwner(`
image = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, True, 8, 38, 25)
image.fill(0x229955ff)
clip.set_image(image)`);
  click(1206, 744);
  const files = () => readdirSync(chats, { recursive: true }).filter(path => path.includes(".files/"));
  await until("synthetic attachment", () => files().length === 1);
  const path = files()[0];
  assert.equal(path.split("/")[0], originalLogs[0].replace(/\.jsonl$/, ".files"));
  assert.match(path, /\.files\/[0-9a-f]{8}-clipboard-1\.png$/);
  const bytes = readFileSync(join(chats, path));
  assert.equal(bytes.subarray(0, 8).toString("hex"), "89504e470d0a1a0a");
  assert.deepEqual([bytes.readUInt32BE(16), bytes.readUInt32BE(20)], [38, 25]);
  picture.kill();
  console.log("Unsent draft and synthetic PNG ready.");
  const other = start("xmessage", "-title", "OtherApp", "Synthetic focus target");
  await until("other application", () => windowNamed("^OtherApp$"));
  const otherId = windowNamed("^OtherApp$");
  async function minimize() {
    x("windowminimize", main);
    x("windowactivate", otherId);
    await until("minimized Consilium with focus elsewhere", () =>
      x("getactivewindow") === otherId && run("xprop", "-id", main, "WM_STATE").includes("Iconic"));
  }
  if (!floating) {
    // Move focus away before minimizing. Read back without clicking the composer.
    x("windowactivate", main);
    await until("main activation before default shortcut", () => x("getactivewindow") === main);
    await draft(original);
    key("Tab");
    await minimize();
    key("ctrl+alt+space");
    await until("default summon restored the minimized app", () =>
      x("getactivewindow") === main && run("xprop", "-id", main, "WM_STATE").includes("Normal"));
    await copied(main, value => value === original, "shortcut focused the original draft");
    assert.equal(quick(), null);
    console.log("Default shortcut restored the window and focused the unchanged draft.");
  } else {
    await minimize();
    const first = await summon();
    type("Discard");
    key("shift+Return");
    type("this");
    x("windowactivate", otherId);
    await until("other application focus", () => x("getactivewindow") === otherId);
    assert.equal(await summon(), first);
    await copied(first, text => text === "Discard\nthis", "preserved multiline note");
    key("Escape");
    await until("editor dismissal", () => !quick());
    x("windowactivate", main);
    await until("main activation", () => x("getactivewindow") === main);
    await draft(original);
    console.log("Re-summoning and Escape preserved both drafts as expected.");
    let expected = original;
    for (const hold of [true, false]) {
      await minimize();
      const editor = await summon();
      type("Cedar");
      key("shift+Return");
      type("Birch");
      await copied(editor, text => text === note, "multiline input");
      if (hold) {
        x("keydown", "Return");
        try {
          await delay(2400);
          owned(editor);
          assert.equal(quick(), editor, "Held Enter closed the editor before release");
        } finally { x("keyup", "Return"); }
      } else {
        key("Return");
      }
      await until("confirmed transfer and restored main window", () => !quick() && x("getactivewindow") === main);
      expected += "\n\n" + note;
      assert.ok(events().every(event => event.kind === "system"), "Enter sent a draft into chat");
      await draft(expected);
      console.log(hold ? "Held Enter added one note." : "A new identical note added a second copy.");
    }
    click(525, 615);
    await delay(350);
    await copied(main, value => value.includes("clipboard-1.png"), "attachment still displayed");
    assert.deepEqual(files(), [path]);
    assert.deepEqual(readFileSync(join(chats, path)), bytes);
    await summon();
    x("windowactivate", main);
    await until("main activation before quit", () => x("getactivewindow") === main);
  }
  owned(main);
  key("alt+F4");
  await until("app shutdown", () => !alive(app));
  assert.equal(app.exitCode, 0);
  assert.ok(!quick());
  if (candidate) assert.equal(JSON.parse(readFileSync(join(live, "ui.json"), "utf8")).page, pageFingerprint(live));
  assert.ok(events().length && events().every(event => event.kind === "system"), "A note entered chat");
  assert.ok(alive(other));
  assert.deepEqual(files(), [path]);
  assert.deepEqual(readFileSync(join(chats, path)), bytes);
  console.log("The original 38 × 25 PNG survived shutdown. No chat messages sent.");
  if (floating) console.log("Quit closed the open floating editor.");
} finally {
  for (const child of children.reverse()) {
    if (!alive(child)) continue;
    child.kill();
    await once(child, "exit", { signal: AbortSignal.timeout(3000) }).catch(() => {});
  }
  if (!children.some(alive)) rmSync(root, { recursive: true, force: true, maxRetries: 3 });
}
