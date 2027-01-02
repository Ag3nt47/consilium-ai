"""Installed Linux scorecard records and filters on a disposable, loopback-only hosted runner."""
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import re
import socket
import sqlite3
import subprocess
import sys
from threading import Thread
import time

import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib

import scorecard_evidence as ev
from scorecard_evidence import require

def command(*args, **opts):
    return subprocess.check_output(args, text=True, timeout=15, **opts).strip()


def x(*args):
    return command("xdotool", *args)


root, node = sys.argv[1:]
root = Path(root).resolve()
env = os.environ
require(env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
        and env.get("RUNNER_OS") == "Linux" and env.get("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai"
        and os.geteuid() != 0 and [name for _, name in socket.if_nameindex()] == ["lo"]
        and root.parent == Path(env["RUNNER_TEMP"]).resolve() and root.name.startswith("scorecard-")
        and Path.home() == root / "home" and env.get("DISPLAY") and env.get("XAUTHORITY")
        and env.get("DBUS_SESSION_BUS_ADDRESS"), "Disposable loopback-only hosted runner required")
require(re.search(r"window id # 0x[1-9a-f]", command("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        and not re.search(r"0x[0-9a-f]+", command("xprop", "-root", "_NET_CLIENT_LIST")),
        "Expected an empty managed Xvfb display")
os.umask(0o077)
binary = "/usr/bin/consilium"
driver = Path(__file__).with_name("scorecard-model.mjs").resolve()
project = root / "primary"
other = root / "other"
data = root / "profile"
calls, failures = [], []
app = None
stage = None


def read(path):
    return json.loads(path.read_text())


def journal(meta):
    return [json.loads(line) for line in meta.with_suffix(".jsonl").read_text().splitlines()]


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def send_json(self, body):
        payload = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def do_GET(self):
        if self.path != "/v1/models":
            return self.send_error(404)
        self.send_json({"data": [{"id": ev.MEMBER}]})

    def do_POST(self):
        try:
            size = int(self.headers.get("Content-Length", "0"))
            require(self.path == "/v1/chat/completions" and 0 < size < 500000, "Unexpected model request")
            body = json.loads(self.rfile.read(size))
            require(stage is not None and stage == len(calls) and body["model"] == ev.MEMBER and
                    self.headers.get("Authorization") == "Bearer fixture-" + ev.MEMBER and
                    not body.get("tools") and not body.get("stream"), "Unexpected transport or repeat")
            messages = body["messages"]
            require(any(ev.request(stage) in m["content"] for m in messages), "Missing exact stage request")
            choices = ev.choices(stage)
            generated = subprocess.run([node, str(driver), str(stage)],
                                       input=json.dumps(dict(messages=messages, choices=choices)),
                                       cwd=root, timeout=140, text=True, check=True, stdout=subprocess.PIPE)
            output = json.loads(generated.stdout.strip().splitlines()[-1])
            answer, usage = output["response"], output["usage"]
            require(answer in choices and usage["prompt_tokens"] > 0 and usage["completion_tokens"] > 0 and
                    usage["total_tokens"] == usage["prompt_tokens"] + usage["completion_tokens"], "Invalid Qwen reply")
            calls.append(dict(stage=stage, answer=answer, input=usage["prompt_tokens"], output=usage["completion_tokens"]))
            print("Qwen CPU scorecard stage", stage + 1, usage, "reply SHA256", sha256(answer.encode()).hexdigest(), flush=True)
            self.send_json({"model": ev.MEMBER, "choices": [{"index": 0, "finish_reason": "stop",
                            "message": {"role": "assistant", "content": answer}}], "usage": usage})
        except Exception as error:
            failures.append(type(error).__name__)
            print("Provider refused request", type(error).__name__, str(error) if type(error) == RuntimeError else "", flush=True)
            self.send_error(400)


def profile():
    opts = {k: env[k] for k in ("DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "LANG", "PATH",
                                "HOME", "TMPDIR", "XDG_RUNTIME_DIR")}
    for key, folder in (("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "config"),
                        ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state"), ("CONSILIUM_DATA", "profile")):
        (root / folder).mkdir()
        opts[key] = str(root / folder)
    opts.update(GDK_BACKEND="x11", GTK_USE_PORTAL="0", WEBKIT_DISABLE_COMPOSITING_MODE="1",
                WEBKIT_DISABLE_DMABUF_RENDERER="1", CONSILIUM_SKILLS_DIR=str(data / "skills"),
                LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="1", GIT_ALLOW_PROTOCOL="file",
                GIT_CONFIG_NOSYSTEM="1", GIT_TERMINAL_PROMPT="0", GIT_CEILING_DIRECTORIES=str(root))

    def save(file, obj):
        with (data / file).open("x") as output:
            json.dump(obj, output)

    save("council.json", dict(members=[ev.MEMBER], default_access="chat", default_workspace=str(project),
                              auto_install_updates=False, auto_update_agent_clis=False, auto_update_switchblade=False,
                              auto_continue=False, auto_run_commands=False, auto_local_backup=False,
                              guides_on_demand=True, live_replies=False, super_harness=False))
    save("features.json", {})
    # Use the custom API transport on loopback with non-secret role markers.
    # No provider accounts, local power controls or credentials are used.
    endpoint = "http://127.0.0.1:%d/v1" % server.server_port
    save("custom-ais.json", [dict(id=who, name=name, model=who, local=False, base_url=endpoint)
                             for who, name in [(ev.MEMBER, "Scorecard Qwen")]])
    save("api-keys.json", {who: {"key": "fixture-" + who} for who in [ev.MEMBER]})
    storage = root / "data" / "io.github.ag3nt47.consilium" / "localstorage"
    storage.mkdir(parents=True)
    db = sqlite3.connect(storage / "tauri_localhost_0.localstorage")
    db.execute("CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL ON CONFLICT FAIL)")
    prefs = dict(autoUpdate=False, autoApplyUi=False, bingWallpaper=False, effects=False)
    db.execute("INSERT INTO ItemTable VALUES(?, ?)", ("consilium.prefs", json.dumps(prefs).encode("utf-16le")))
    db.commit()
    db.close()
    return opts


def until(label, read_state, seconds=32):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        require(app.poll() is None and not failures, "Desktop or provider failed before " + label)
        for _ in range(64):
            if not context.pending():
                break
            context.iteration(False)
        try:
            result = read_state()
            if result:
                return result
        except (GLib.Error, json.JSONDecodeError, FileNotFoundError):
            pass
        time.sleep(0.2)
    raise RuntimeError("Timed out waiting for " + label)


def locate():
    try:
        return x("search", "--all", "--onlyvisible", "--pid", str(app.pid), "--name", "^Consilium$")
    except subprocess.CalledProcessError:
        return None


def children(item):
    for i in range(item.get_child_count()):
        part = item.get_child_at_index(i)
        if part:
            yield part


def controls():
    stack = [a for a in children(desktop) if a.get_process_id() == app.pid]
    for _ in range(5000):
        if not stack:
            return
        part = stack.pop()
        yield part
        stack.extend(reversed(list(children(part))))
    raise RuntimeError("Accessibility tree limit")


def norm(text):
    return "".join((text or "").casefold().split())


def value(part):
    api = part.get_text_iface()
    return (Atspi.Text.get_text(api, 0, -1) or "") if api else ""


def visible(*labels):
    combined = "".join(norm(field) for p in controls() for field in (p.get_name(), value(p)))
    return all(norm(item) in combined for item in labels)


def owned():
    require(x("getactivewindow") == window and x("getwindowpid", window) == str(app.pid)
            and Path("/proc/%d/exe" % app.pid).resolve() == Path(binary), "Wrong installed window")


def in_scope(part, name):
    for _ in range(40):
        part = part.get_parent()
        if not part or norm(part.get_name()) == "waitingrequests":
            return False
        if norm(part.get_name()) == name:
            return True
    return False


def activate(pattern, scope=None, count=1, role=None):
    def find():
        matches = [p for p in controls() if (p.get_role_name() == role if role else ("button" in p.get_role_name() or "menu item" in p.get_role_name()))
                   and re.fullmatch(pattern, norm(p.get_name())) and (not scope or in_scope(p, scope))
                   and p.get_state_set().contains(Atspi.StateType.ENABLED)]
        require(len(matches) <= count, "Ambiguous control")
        return matches[0] if len(matches) == count else None

    part = until(pattern, find)
    owned()
    action = part.get_action_iface()
    require(action and action.get_n_actions() and action.do_action(0), "Cannot activate " + pattern)
    print("Activated", pattern)
    time.sleep(0.4)




def cli(*args):
    run = subprocess.run([binary, *args], env=opts, cwd=root, text=True, timeout=180,
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if run.returncode:
        print("Fixture CLI failed:", run.stdout[-3000:], flush=True)
    require(run.returncode == 0 and not failures, "Installed CLI did not complete")


def new_chat(title, folder):
    old = set((data / "conversations").glob("*.json"))
    cli("new", title, "--folder", str(folder))
    fresh = [p for p in (set((data / "conversations").glob("*.json")) - old)
             if re.fullmatch("[0-9a-f-]{36}", p.stem)]
    require(len(fresh) == 1 and read(fresh[0])["workspace"] == str(folder), "Wrong new chat profile")
    return fresh[0]


def select(label, chosen, option):
    def find():
        boxes = [p for p in controls() if p.get_role_name() == "combo box" and in_scope(p, "scorecard")
                 and norm(p.get_name()).startswith(norm(label))
                 and p.get_state_set().contains(Atspi.StateType.ENABLED)]
        require(len(boxes) <= 1, "Ambiguous scorecard picker " + label)
        return boxes[0] if boxes else None

    def selected():
        box = find()
        return box and norm(box.get_name()) == norm(label + " " + chosen)

    def settle(seconds=2):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            for _ in range(48):
                if not context.pending():
                    break
                context.iteration(False)
            if selected():
                return True
            time.sleep(0.1)
        return False

    def options(parent, depth=0):
        if depth > 3:
            return []
        result = []
        for index in range(parent.get_child_count()):
            child = parent.get_child_at_index(index)
            if child is None:
                continue
            if norm(child.get_name()) == norm(chosen):
                result.append((parent, index, child))
            result.extend(options(child, depth + 1))
        return result

    box = until("named scorecard picker " + label, find)
    if selected():
        return
    owned()
    # Prefer the exposed selection operation, not assumptions about an opened popup's keys.
    matches = options(box)
    if len(matches) == 1:
        parent, index, child = matches[0]
        iface = parent.get_selection_iface()
        if iface:
            try:
                iface.select_child(index)
            except GLib.Error:
                pass  # The closed native select may not expose selection at this layer.
            if settle():
                print("Selected", label, chosen, "via accessibility selection", flush=True)
                return
    component = box.get_component_iface()
    require(component and component.grab_focus(), "Cannot focus named scorecard picker")
    until("focused " + label, lambda: find().get_state_set().contains(Atspi.StateType.FOCUSED), 6)
    owned()
    # In WebKitGTK a closed native select supports Home/Down. Do not send Space or
    # Enter until a native popup is deliberately requested. Check the chosen value.
    x("key", "Home")
    for _ in range(option):
        x("key", "Down")
    if settle():
        print("Selected", label, chosen, "via focused select", flush=True)
        return
    box = until("picker after keyboard attempt " + label, find)
    require(box.get_component_iface().grab_focus(), "Cannot refocus native picker")
    until("focused " + label, lambda: find().get_state_set().contains(Atspi.StateType.FOCUSED), 6)
    owned()
    x("key", "alt+Down")
    time.sleep(0.3)
    matches = options(find())
    if len(matches) == 1:
        parent, index, child = matches[0]
        action = child.get_action_iface()
        if action and action.get_n_actions():
            action.do_action(0)
            if settle():
                print("Selected", label, chosen, "via named popup option", flush=True)
                return
    # Last bounded attempt against the explicitly opened picker; never accept
    # the old scope or the wrong option even if a stale summary is on screen.
    x("key", "Home")
    for _ in range(option):
        x("key", "Down")
    x("key", "Return")
    require(settle(), "Native picker did not select " + chosen)
    print("Selected", label, chosen, "via native popup keys", flush=True)


def copied(scope, kind):
    # A new marker rules out every previously copied report. Clipboard is private Xvfb only.
    subprocess.run(["xclip", "-selection", "clipboard", "-i"], input=b"scorecard-copy-pending",
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=5, check=True)
    activate("copysummary", "scorecard")
    until("copy acknowledgement", lambda: visible("Summary copied."))
    def get_copy():
        result = subprocess.run(["xclip", "-selection", "clipboard", "-o"], timeout=5, check=True,
                                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout.decode()
        return result if result != "scorecard-copy-pending" else None
    result = until("fresh copied scorecard", get_copy)
    expected = ev.verify_summary(result, calls, scope, kind)
    # Match the exact count even below the minimum, where the main cell says too few.
    count_text = re.search(r"\d+ of \d+ finished", expected).group(0)
    until("visible scorecard count " + kind, lambda: visible(count_text))
    print("Native scorecard", scope, kind, expected, flush=True)


server = HTTPServer(("127.0.0.1", 0), Provider)
Thread(target=server.serve_forever, daemon=True).start()
Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()
chats = {}
try:
    project.mkdir()
    other.mkdir()
    for p in (project, other):
        (p / "fixture.txt").write_text("Disposable task status fixture. No edits or commands required.\n")
    project_bytes = {p: (p / "fixture.txt").read_bytes() for p in (project, other)}
    opts = profile()
    chats = {"project": new_chat("Primary scorecard fixture", project),
             "other": new_chat("Other scorecard fixture", other)}
    board = data / "conversations" / "network.tasks.json"
    for i, (scope, _, _) in enumerate(ev.STAGES):
        stage = i
        cli("ask", "-c", chats[scope].stem, ev.request(stage))
        require(len(calls) == i + 1 and not failures, "Expected one genuine Qwen reply")
        stage = None
    histories = {scope: journal(meta) for scope, meta in chats.items()}
    ev.verify_history(histories, calls, read(board))
    print("Verified actual five model replies, ten distinct task labels, one historical removal and exact reported usage.",
          "Tokens", sum(c["input"] + c["output"] for c in calls), flush=True)
    # The last CLI request was in the primary project. The UI chooses the last conversation.
    app = subprocess.Popen([binary], env=opts, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    window = until("native installed window", locate, 65)
    require(window.isdigit(), "Expected one desktop window")
    x("windowactivate", "--sync", window)
    until("chat selection", lambda: visible("Chat Selection"), 45)
    owned()
    x("key", "ctrl+k")
    until("command palette", lambda: visible("New Conversation", "Show Token Usage"))
    x("type", "--delay", "20", "Show Token Usage")
    activate("showtokenusageconversation&dailytotals|showtokenusage")
    until("usage", lambda: visible("Token Usage", "Scorecard"))
    watched = [board, *(m.with_suffix(".jsonl") for m in chats.values())]
    before = {p: sha256(p.read_bytes()).hexdigest() for p in watched}
    # WebKit exposes aria-haspopup=dialog buttons as combo boxes; the installed
    # Token Usage control was observed with the exact name SCORECARD and this role.
    activate("scorecard", role="combo box")
    until("scorecard", lambda: visible("Figures for each AI in this council", "Counted from", "Copy summary", "6 of 9 finished"))
    copied("project", "all")
    select("Task kind", "Code", 1) # Code
    copied("project", "code")
    select("Task kind", "Writing", 4) # Writing
    copied("project", "writing")
    select("Task kind", "Unavailable", 6) # Unavailable
    copied("project", "unknown")
    select("Task kind", "All tasks", 0) # All tasks
    select("Counted from", "Every conversation", 1) # All conversations
    copied("all", "all")
    select("Task kind", "Data", 2) # Data
    copied("all", "data")
    require(before == {p: sha256(p.read_bytes()).hexdigest() for p in watched}, "Scorecard changed read-only records")
    owned()
    x("key", "Escape")
    owned()
    x("key", "alt+F4")
    require(app.wait(timeout=25) == 0, "Unexpected installed app exit")
    ev.verify_history({scope: journal(meta) for scope, meta in chats.items()}, calls, read(board))
    require(before == {p: sha256(p.read_bytes()).hexdigest() for p in watched} and not failures and
            len(calls) == 5 and all(set(p.iterdir()) == {p / "fixture.txt"} and
            (p / "fixture.txt").read_bytes() == project_bytes[p] for p in (project, other)),
            "Unexpected mutation or dispatch after read-only scorecard")
    print("Verified native filters, fresh copied summaries, ten historical labels, unchanged journals, board and projects.")
except Exception:
    print("Scorecard stage", stage, "calls", len(calls), "provider failures", failures, flush=True)
    if app and app.poll() is None:
        try:
            for part in controls():
                name = part.get_name() or ""
                if re.search("scorecard|token usage|counted from|task kind|summary|finished", name, re.I):
                    print(part.get_role_name(), name[:160], flush=True)
        except GLib.Error:
            print("Accessibility tree retired")
    raise
finally:
    if app and app.poll() is None:
        app.terminate()
        try:
            app.wait(timeout=10)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait(timeout=10)
    server.shutdown()
    server.server_close()
    Atspi.exit()
