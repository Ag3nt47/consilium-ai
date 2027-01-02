"""Installed Linux optimization acceptance on a disposable, loopback-only hosted runner."""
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

import evolution_evidence as ev
from evolution_evidence import require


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
        and root.parent == Path(env["RUNNER_TEMP"]).resolve() and root.name.startswith("evolution-")
        and Path.home() == root / "home" and env.get("DISPLAY") and env.get("XAUTHORITY")
        and env.get("DBUS_SESSION_BUS_ADDRESS"), "Disposable loopback-only hosted runner required")
require(re.search(r"window id # 0x[1-9a-f]", command("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        and not re.search(r"0x[0-9a-f]+", command("xprop", "-root", "_NET_CLIENT_LIST")),
        "Expected an empty managed Xvfb display")
os.umask(0o077)
binary = "/usr/bin/consilium"
driver = Path(__file__).with_name("evolution-model.mjs").resolve()
project = root / "project"
data = root / "profile"
questions = data / "feature-asks"
records = data / "evolve.json"
source = "Iris packet fixture"
calls, failures, decisions = [], [], []
app = None


def read(path):
    return json.loads(path.read_text())


def journal():
    return [json.loads(line) for line in transcript.read_text().splitlines()]


def verify_decisions():
    expected = []
    for mark, question, answer in decisions:
        expected.extend([("consilium", [question]), ("human", answer + ": " + question)])
    actual = []
    for event in journal():
        if event.get("requests") or (event["sender"] == "human" and event["text"] != source):
            require(not event.get("trigger") and not event.get("via") and not event.get("source_event")
                    and event["conversation"] == chat, "Decision from another source")
            actual.append((event["sender"], event.get("requests") or event["text"]))
    require(actual == expected, "Wrong request sequence or decision")
    for mark, question, answer in decisions:
        decision, = [e for e in journal() if e["sender"] == "human" and e["text"] == answer + ": " + question]
        require((questions / (mark + ".answered")).read_text() == decision["id"], "Wrong claimed decision")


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
        self.send_json({"data": [{"id": who} for who in ev.MEMBERS]})

    def do_POST(self):
        try:
            size = int(self.headers.get("Content-Length", "0"))
            require(self.path == "/v1/chat/completions" and 0 < size < 65536 and len(calls) < 9,
                    "Unexpected model request")
            body = json.loads(self.rfile.read(size))
            require(self.headers.get("Authorization") == "Bearer fixture-iris" and body["model"] == "iris"
                    and not body.get("tools") and not body.get("stream"), "Unexpected Council transport")
            require(len(decisions) == 2 and decisions[-1][2] == "Approved", "Unapproved model call")
            verify_decisions()
            ev.project_check(project, base)
            system, prompt = (message["content"] for message in body["messages"])
            require("You improve a few source files" in system and "@@FIND" in system and ev.GOAL in prompt
                    and ev.MEASURE in prompt and source not in prompt and "[HUMAN_ONLY]" not in prompt
                    and "previous-sample.txt" not in prompt and "Tried so far:" in prompt, "Wrong optimization scope")
            snapshot = re.search(r"The files as they are in #(\d+):\s+===== pack\.py =====\nWIDTH = ([1-8])\n", prompt)
            require(snapshot, "No identified parent file")
            parent, width = map(int, snapshot.groups())
            require(ev.source(width) in prompt, "Wrong input code")
            result = subprocess.run([node, driver, str(width), str(len(calls) + 1)], input=json.dumps(body["messages"]),
                                    text=True, cwd=root, timeout=80, check=True, stdout=subprocess.PIPE)
            generated = json.loads(result.stdout.strip().splitlines()[-1])
            answer, usage = generated["response"], generated["usage"]
            require(usage["prompt_tokens"] > 0 and usage["completion_tokens"] > 0 and
                    usage["total_tokens"] == usage["prompt_tokens"] + usage["completion_tokens"], "Invalid usage")
            _, target = ev.edit(answer, width)
            calls.append((parent, width, answer, usage["total_tokens"]))
            print("Qwen CPU", len(calls), "parent", parent, "width", width, "to", target,
                  usage, "reply SHA256", sha256(answer.encode()).hexdigest())
            self.send_json({"model": "iris", "choices": [{"index": 0, "finish_reason": "stop",
                            "message": {"role": "assistant", "content": answer}}], "usage": usage})
        except Exception as error:
            failures.append(True)
            print("Provider rejected a request:", type(error).__name__,
                  str(error) if type(error) == RuntimeError else "")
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

    save("council.json", dict(members=list(ev.MEMBERS), default_access="chat", default_workspace=str(project),
                              auto_install_updates=False, auto_update_agent_clis=False, auto_update_switchblade=False,
                              auto_continue=False, auto_run_commands=False, auto_local_backup=False,
                              live_replies=False, super_harness=False))
    save("features.json", {"evolve_code": True})
    # Use the custom API transport on loopback with non-secret role markers.
    # No provider accounts, local power controls or credentials are used.
    endpoint = "http://127.0.0.1:%d/v1" % server.server_port
    save("custom-ais.json", [dict(id=who, name=name, model=who, local=False, base_url=endpoint)
                             for who, name in ev.MEMBERS.items()])
    save("api-keys.json", {who: {"key": "fixture-" + who} for who in ev.MEMBERS})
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


def activate(label, pattern, scope=None, tab=False):
    def find():
        matches = []
        for part in controls():
            role = part.get_role_name()
            # WebKitGTK exposes the Review diff button with aria-haspopup="dialog"
            # as a combo box. Keep the exception local to this exact dialog opener.
            allowed = "tab" in role if tab else "button" in role
            if pattern == "reviewdiff" and scope == "trialandmeasurement" and role == "combo box":
                allowed = True
            if allowed and re.fullmatch(pattern, norm(part.get_name())):
                if part.get_state_set().contains(Atspi.StateType.ENABLED) and (not scope or in_scope(part, scope)):
                    matches.append(part)
        require(len(matches) <= 1, "Ambiguous control for " + label)
        return matches[0] if matches else None

    part = until(label, find)
    owned()
    action = part.get_action_iface()
    require(action and action.get_n_actions() and action.do_action(0), "Cannot activate " + label)
    print("Activated", label)
    time.sleep(0.4)


def open_panel():
    owned()
    x("key", "ctrl+k")
    until("command palette", lambda: visible("New Conversation", "Control Room"))
    owned()
    x("type", "--delay", "25", "Trial and measurement")
    activate("optimization panel", "trialandmeasurement.*")


def fill(label, wanted):
    def find():
        items = [p for p in controls() if p.get_state_set().contains(Atspi.StateType.EDITABLE)
                 and norm(p.get_name()).startswith(label) and in_scope(p, "trialandmeasurement")]
        require(len(items) <= 1, "Ambiguous input for " + label)
        return items[0] if items else None

    part = until("input " + label, find)
    owned()
    require(part.get_component_iface().grab_focus(), "Cannot focus " + label)
    until("focused " + label, lambda: part.get_state_set().contains(Atspi.StateType.FOCUSED), 6)
    owned()
    x("type", "--delay", "20", wanted)
    until("exact " + label, lambda: value(part) == wanted)


def start():
    open_panel()
    activate("New run", "newrun", tab=True)
    until("pilot and project check", lambda: visible("Iris Qwen", ev.CHECK, "Up to 9 changes"))
    fill("whatshouldgetbetter", ev.GOAL)
    fill("commandthatmeasuresit", ev.MEASURE)
    fill("afileoftheproject", "pack.py")
    activate("add the one allowed file", "add", "trialandmeasurement")
    until("selected source", lambda: visible("Leave out pack.py"))
    activate("Ask to start", "asktostart", "trialandmeasurement")


def decide(action, approve):
    def pending():
        cards = [p for p in questions.glob("*.json") if not p.with_suffix(".answered").exists()]
        require(len(cards) <= 1, "Multiple pending questions")
        if cards:
            mark = cards[0].stem
            card = read(cards[0])
            ev.verify_card(card, mark, chat, action)
            if any(e["sender"] == "consilium" and e.get("requests") == [card["request"]] for e in journal()):
                return mark, card["request"]
        return None

    mark, question = until("question bound to exact action", pending)
    until("visible approval mark and commit", lambda: visible(mark, base[:10]))
    require(pending() == (mark, question), "Question changed before decision")
    answer = "Approved" if approve else "Denied"
    decisions.append((mark, question, answer))
    activate(answer, "approvethisrequest" if approve else "denythisrequest", "conversationandexplainability")
    until("claimed decision", lambda: (questions / (mark + ".answered")).is_file())
    verify_decisions()


def trial(state):
    runs = read(records)
    if not runs:
        return None
    one, = runs
    require(one["state"] not in ("failed", "no_gain", "stopped"), "Run ended before " + state)
    return one if one["state"] == state else None


def samples():
    return (root / "samples").read_text().splitlines()


def check_merge():
    require(trial("merged") == dict(ready, state="merged") and not failures, "Run changed on merge")
    verify_decisions()
    ev.project_check(project, base, ready, width, merged=True)
    ev.verify(trial("merged"), project, base, chat, calls, samples(), "merged")
    require(not list((data / "night").glob("evolve-*")), "Disposable copy was retained")


server = HTTPServer(("127.0.0.1", 0), Provider)
Thread(target=server.serve_forever, daemon=True).start()
Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()
try:
    base = ev.make_project(project)
    opts = profile()
    command(binary, "new", "Packet trial", "--folder", str(project), env=opts, cwd=root)
    command(binary, "say", source, env=opts, cwd=root)
    transcript, = (data / "conversations").glob("*.jsonl")
    chat = transcript.stem
    require(read(transcript.with_suffix(".json"))["workspace"] == str(project), "Missing fixture project")
    app = subprocess.Popen([binary], env=opts, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    window = until("installed window", locate, 60)
    require(window.isdigit(), "Expected one desktop window")
    x("windowactivate", "--sync", window)
    until("fixture chat", lambda: visible(source, "Chat Selection"), 60)
    print("Started installed trial with one synthetic project", base)
    action = ev.run_action(project, base)
    start()
    decide(action, False)
    time.sleep(2)
    require(not calls and not records.exists() and not (root / "samples").exists()
            and not list((data / "night").glob("evolve-*")), "Denial started a run")
    ev.project_check(project, base)
    print("Denial left no calls, checks, measurements or branch.")
    start()
    decide(action, True)
    ready = until("measured winner", lambda: trial("ready"), 480)
    width = ev.verify(ready, project, base, chat, calls, samples())
    ev.project_check(project, base, ready, width)
    print("Nine Qwen edits in three rounds. Unique measured variants including start",
          sum(s.startswith("check ") for s in samples()), "total scores", sum(s.startswith("score ") for s in samples()),
          "selected width", width, "proof", ready["proof"], "tokens", ready["tokens"])
    open_panel()
    until("unmerged result", lambda: visible("Better, waiting for you", "Both were measured again", ev.GOAL))
    activate("Review diff", "reviewdiff", "trialandmeasurement")
    activate("Unified diff", "unifieddiff")
    until("exact diff and commit", lambda: visible(ready["commit"], "-WIDTH = 2", "+WIDTH = " + str(width),
          "def packets(records)"))
    ev.project_check(project, base, ready, width)
    activate("request reviewed merge", "asktomergeit", "reviewdiff")
    decide(ev.merge_action(project, base, ready), True)
    until("local merge", lambda: trial("merged"))
    check_merge()
    open_panel()
    until("merged panel", lambda: visible("Merged", ev.GOAL, "Every change tried"))
    activate("close panel", "done", "trialandmeasurement")
    owned()
    x("key", "alt+F4")
    require(app.wait(timeout=25) == 0, "Unexpected app exit")
    check_merge()
    print("Verified both approvals, exact merge parents, clean checkout and unchanged checks after exit",
          ev.git(project, "rev-parse", "HEAD"), "No remote, tag or release.")
except Exception:
    if app and app.poll() is None:
        try:
            print("Provider calls", len(calls), "cards", len(decisions))
            if records.exists():
                for record in read(records):
                    print("State", record["state"], "candidates", len(record["candidates"]), "best", record["best"])
            if (root / "samples").exists():
                print("Checks and measurements", len(samples()))
            for part in controls():
                label = norm(part.get_name())
                match = re.search("trialandmeasurement|newrun|asktostart|approve|deny|reviewdiff|unifieddiff|"
                                  "controlroom|irisqwen|noai|asktomerge|better,waiting|whatshould|commandthat|"
                                  "conversationandexplainability|evolv|merged|done|chatselection|afileoftheproject|"
                                  "leaveout|check.py|upto9|source|resize|benchmark|add$",
                                  label + norm(value(part)))
                if match or part.get_state_set().contains(Atspi.StateType.EDITABLE):
                    print(part.get_role_name(), match.group(0) if match else "input", len(label),
                          "enabled", part.get_state_set().contains(Atspi.StateType.ENABLED))
        except GLib.Error:
            print("Accessibility tree retired")
    raise
finally:
    if app and app.poll() is None:
        app.terminate()
        app.wait(timeout=10)
    server.shutdown()
    server.server_close()
    Atspi.exit()
