"""Installed Linux mission proof and undo on a disposable, loopback-only hosted runner."""
from hashlib import sha256
from http.client import HTTPConnection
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

import mission_evidence as ev
from mission_evidence import require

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
        and root.parent == Path(env["RUNNER_TEMP"]).resolve() and root.name.startswith("mission-")
        and Path.home() == root / "home" and env.get("DISPLAY") and env.get("XAUTHORITY")
        and env.get("DBUS_SESSION_BUS_ADDRESS"), "Disposable loopback-only hosted runner required")
require(re.search(r"window id # 0x[1-9a-f]", command("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        and not re.search(r"0x[0-9a-f]+", command("xprop", "-root", "_NET_CLIENT_LIST")),
        "Expected an empty managed Xvfb display")
os.umask(0o077)
binary = "/usr/bin/consilium"
driver = Path(__file__).with_name("mission-model.mjs").resolve()
project = root / "project"
data = root / "profile"
calls, failures = [], []
app = None
phase = "setup"


def read(path):
    return json.loads(path.read_text())


def journal():
    return [json.loads(line) for line in transcript.read_text().splitlines()]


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
            require(phase == "mission" and body["model"] == ev.MEMBER and
                    self.headers.get("Authorization") == "Bearer fixture-" + ev.MEMBER and
                    not body.get("tools") and not body.get("stream") and len(calls) < 3,
                    "Unexpected Council transport or excessive calls")
            prompt = "\n".join(m["content"] for m in body["messages"])
            require(ev.GOAL in prompt and all(text in prompt for text in ev.CONDITIONS), "Mission context missing")
            stage = ["premature", "work", "finish"][len(calls)]
            picked = ""
            if stage == "work":
                require(not result.exists() and "The mission is not done yet" in prompt and
                        read(missions)[0]["tries"] == 1, "Premature proof not held")
            if stage == "finish":
                picked = calls[1]["command"]
                require(result.read_bytes() == b"MISSION-OK\n" and picked in prompt and
                        any(e["text"].startswith("Ran command from ") and "(exit 0, succeeded" in e["text"]
                            for e in journal() if e["sender"] == "human"), "No actual command receipt")
            generated = subprocess.run([node, str(driver), stage, picked], input=json.dumps(body["messages"]),
                                       cwd=root, timeout=130, text=True, check=True, stdout=subprocess.PIPE)
            output = json.loads(generated.stdout.strip().splitlines()[-1])
            answer, usage = output["response"], output["usage"]
            require(usage["prompt_tokens"] > 0 and usage["completion_tokens"] > 0 and
                    usage["total_tokens"] == usage["prompt_tokens"] + usage["completion_tokens"], "Invalid usage")
            admitted = [c for c in ev.ALLOWED if c in answer]
            require(len(admitted) == 1, "Model did not emit exactly one bounded command")
            command = admitted[0]
            expected = ('\x60\x60\x60bash\n' + command + '\n\x60\x60\x60') if stage == "work" else (
                "MISSION: done\nPROOF 1: file result.txt\nPROOF 2: command " + command)
            require(answer == expected and (stage != "finish" or command == picked), "Model reply does not match stage")
            calls.append(dict(stage=stage, answer=answer, command=command, tokens=usage["total_tokens"]))
            print("Qwen CPU", stage, usage, "reply SHA256", sha256(answer.encode()).hexdigest(), flush=True)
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
                              auto_continue=True, auto_run_commands=False, auto_local_backup=False,
                              guides_on_demand=True, live_replies=False, super_harness=False))
    save("features.json", {})
    # Use the custom API transport on loopback with non-secret role markers.
    # No provider accounts, local power controls or credentials are used.
    endpoint = "http://127.0.0.1:%d/v1" % server.server_port
    save("custom-ais.json", [dict(id=who, name=name, model=who, local=False, base_url=endpoint)
                             for who, name in [(ev.MEMBER, "Mission Qwen")]])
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


def activate(pattern, scope=None, count=1):
    def find():
        matches = [p for p in controls() if ("button" in p.get_role_name() or "menu item" in p.get_role_name())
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




def git(*args):
    return command("git", "-C", str(project), *args)


def project_ok(include_result=False):
    require(git("rev-parse", "HEAD") == base and git("write-tree") == staged and
            git("branch", "--show-current") == "main" and not git("remote") and not git("tag") and
            (project / "caption.txt").read_bytes() == b"Staged caption\n" and
            (project / ".consilium/checks.txt").read_text() == ev.CHECK + "\n" and
            (project / "verify.py").read_text() == check_text, "Project ownership or original files changed")
    status = git("status", "--porcelain")
    require(status == ("M  caption.txt\n?? result.txt" if include_result else "M  caption.txt").strip(),
            "Unexpected project changes")
    return (result.read_bytes() == b"MISSION-OK\n") if include_result else not result.exists()


def fill_mission():
    def fields():
        found = [p for p in controls() if p.get_state_set().contains(Atspi.StateType.EDITABLE)
                 and p.get_state_set().contains(Atspi.StateType.ENABLED) and in_scope(p, "mission")]
        if len(found) != 2:
            return None
        return found
    parts = until("two editable mission fields", fields)
    for part, text in zip(parts, (ev.GOAL, "\n".join(ev.CONDITIONS))):
        owned()
        component = part.get_component_iface()
        require(component and component.grab_focus(), "Could not focus editable field")
        x("key", "ctrl+a")
        for index, line in enumerate(text.splitlines()):
            if index:
                x("key", "Return")
            x("type", "--delay", "8", line)
        time.sleep(0.3)
        require(value(part) == text, "Wrong mission field content")


server = HTTPServer(("127.0.0.1", 0), Provider)
Thread(target=server.serve_forever, daemon=True).start()
Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()
result = project / "result.txt"
missions = None
try:
    project.mkdir()
    git("init", "--quiet", "-b", "main")
    git("config", "user.name", "Mission Fixture")
    git("config", "user.email", "mission@localhost")
    (project / "caption.txt").write_text("Original caption\n")
    (project / ".consilium").mkdir()
    (project / ".consilium/checks.txt").write_text(ev.CHECK + "\n")
    check_text = "from pathlib import Path\nassert Path('result.txt').read_bytes() == b'MISSION-OK\\n'\n"
    (project / "verify.py").write_text(check_text)
    git("add", ".")
    git("commit", "--quiet", "-m", "Initial mission fixture")
    base = git("rev-parse", "HEAD")
    (project / "caption.txt").write_text("Staged caption\n")
    git("add", "caption.txt")
    staged = git("write-tree")
    opts = profile()
    command(binary, "new", "Mission fixture", "--folder", str(project), env=opts, cwd=root)
    meta, = [p for p in (data / "conversations").glob("*.json") if re.fullmatch("[0-9a-f-]{36}", p.stem)]
    chat = meta.stem
    require(read(meta)["workspace"] == str(project), "Wrong fixture folder")
    transcript = meta.with_suffix(".jsonl")
    missions = data / "missions" / (chat + ".json")
    # Only the disposable chat gets ordinary auto-run (no unrestricted project grant).
    # The model can emit one of two allowlisted writes to the fixture only.
    (meta.parent / "auto-run.json").write_text(json.dumps([chat]))
    app = subprocess.Popen([binary], env=opts, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    window = until("native installed window", locate, 65)
    require(window.isdigit(), "Expected a single desktop window")
    x("windowactivate", "--sync", window)
    until("chat", lambda: visible("Chat Selection"), 45)
    owned()
    x("key", "ctrl+k")
    until("command palette", lambda: visible("New Conversation", "Control Room"))
    owned()
    x("type", "--delay", "25", "Mission")
    activate("missiongivethecouncilonejob,withacheckedend,areportandundo")
    until("mission dialog", lambda: visible("What should be done?", "Done when", "Start mission", "Auto-run is on"))
    fill_mission()
    require(not calls and not missions.exists() and project_ok(), "Mission started before explicit action")
    phase = "mission"
    activate("startmission", "mission")
    def finished():
        if not missions.exists():
            return None
        items = read(missions)
        require(len(items) == 1, "Unexpected other mission")
        state = items[0]["state"]
        if state == "gaps" or state == "stopped":
            print("Mission ended with", items[0].get("report", {}).get("gaps"), flush=True)
            raise RuntimeError("Mission did not finish")
        return items[0] if state == "finished" else None
    record = until("proved mission", finished, 570)
    phase = "completed"
    require(project_ok(True), "Result bytes not exact")
    selected = ev.verify(record, journal(), calls)
    print("Verified one rejected premature claim, three real Qwen replies, one actual command and two proofs.",
          "Tokens", record["report"]["tokens"], "checks", record["report"]["checks"], flush=True)
    until("native mission report", lambda: visible("Finished", "result.txt", "Checks", "1 file changed", "Undo"), 45)
    activate("undo…|undo\\.\\.\\.", "mission")
    until("undo confirmation", lambda: visible("Undo the mission", "Keep it"))
    require(project_ok(True) and read(missions)[0]["undone"] is None, "Undo occurred before confirmation")
    activate("undothemission", "mission")
    def undone():
        now = read(missions)[0]
        return now if now["undone"] is not None else None
    final = until("saved undo", undone, 30)
    ev.verify_undo(final, record, project_ok())
    owned()
    x("key", "alt+F4")
    require(app.wait(timeout=25) == 0, "Unexpected installed process exit")
    ev.verify_undo(read(missions)[0], record, project_ok())
    require(len(calls) == 3 and not failures, "More model activity after report")
    print("Verified undo after explicit confirmation: result removed, staged bytes and HEAD retained, report unchanged.",
          "No push, external endpoint, credential or real user project.")
except Exception:
    print("Stage", phase, "calls", len(calls), "provider failures", failures, flush=True)
    if missions and missions.is_file():
        data_state = read(missions)[0]
        print("Mission state", data_state["state"], "tries", data_state["tries"],
              "report", data_state.get("report"), flush=True)
    if missions and transcript.is_file():
        print("Journal", [(r["seq"], r["kind"], r["sender"]) for r in journal()], flush=True)
    if app and app.poll() is None:
        try:
            for part in controls():
                match = re.search("mission|whatshouldbedone|donewhen|condition|autoru[nm]|undo|finished|startmission|chatselection",
                                  norm(part.get_name()) + norm(value(part)))
                if match:
                    print(part.get_role_name(), match.group(0), "editable",
                          part.get_state_set().contains(Atspi.StateType.EDITABLE))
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
