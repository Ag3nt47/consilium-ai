"""Run native human and TITLE-line renames in an isolated installed Linux desktop."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import sys
from threading import Event, Thread
import time
from uuid import UUID

import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def command(*args, **opts):
    return subprocess.check_output(args, text=True, timeout=20, **opts).strip()


def x(*args):
    return command("xdotool", *args)


base, = sys.argv[1:]
base = Path(base).resolve()
env = os.environ
require(env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
        and env.get("RUNNER_OS") == "Linux" and env.get("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai"
        and os.geteuid() != 0 and [name for _, name in socket.if_nameindex()] == ["lo"]
        and base.parent == Path(env["RUNNER_TEMP"]).resolve() and base.name.startswith("conversation-rename-")
        and Path.home() == base / "home"
        and env.get("DISPLAY") and env.get("XAUTHORITY") and env.get("DBUS_SESSION_BUS_ADDRESS"),
        "Disposable loopback-only hosted runner required")
require(re.search(r"window id # 0x[1-9a-f]", command("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        and not re.search(r"0x[0-9a-f]+", command("xprop", "-root", "_NET_CLIENT_LIST")),
        "Expected an empty managed Xvfb display")

os.umask(0o077)
binary = Path("/usr/bin/consilium")
data, project = base / "profile", base / "project"
data.mkdir()
project.mkdir()
options = {k: env[k] for k in ("DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "LANG", "PATH", "HOME")}
for key, folder in (("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "config"), ("XDG_CACHE_HOME", "cache"),
                    ("XDG_RUNTIME_DIR", "app-runtime"), ("XDG_STATE_HOME", "state"), ("TMPDIR", "app-tmp")):
    (base / folder).mkdir()
    options[key] = str(base / folder)
options.update(CONSILIUM_DATA=str(data), GDK_BACKEND="x11", GTK_USE_PORTAL="0", WEBKIT_DISABLE_COMPOSITING_MODE="1",
               WEBKIT_DISABLE_DMABUF_RENDERER="1", CONSILIUM_SKILLS_DIR=str(data / "skills"),
               LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="1")
(data / "features.json").write_text("{}")

INITIAL = "Willow plans"
MANUAL = "Willow checklist"
CANCEL = "Willow discarded"
AUTOMATIC = "Willow review"
ASK = "Give this sample chat a concise title. No tools. Willow742"
REPLY = "TITLE: " + AUTOMATIC
PILOT = "orchid"
NOTICE = "Orchid Pilot renamed the conversation to “" + AUTOMATIC + "”."
ticket = secrets.token_hex(16)
waiting, release = Event(), Event()
calls, failures = [], []


class Pilot(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, body):
        payload = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def do_GET(self):
        if self.path != "/v1/models":
            return self.send_error(404)
        self.reply({"data": [{"id": PILOT}]})

    def do_POST(self):
        try:
            size = int(self.headers.get("Content-Length", "0"))
            require(0 < size < 1000000 and self.path == "/v1/chat/completions"
                    and self.headers.get("Authorization") == "Bearer " + ticket, "Unexpected caller")
            body = json.loads(self.rfile.read(size))
            require(not calls and body["model"] == PILOT and ASK in body["messages"][-1]["content"],
                    "Extra or changed prompt")
            calls.append(PILOT)
            waiting.set()
            require(release.wait(40), "Title editor never opened")
            self.reply({"choices": [{"message": {"role": "assistant", "content": REPLY}}],
                        "usage": {"prompt_tokens": 12, "completion_tokens": 4, "total_tokens": 16}})
        except Exception:
            failures.append(True)
            self.send_error(400)


server = ThreadingHTTPServer(("127.0.0.1", 0), Pilot)
Thread(target=server.serve_forever, daemon=True).start()
(data / "council.json").write_text(json.dumps(dict(
    members=[PILOT], default_access="chat", auto_install_updates=False, auto_update_agent_clis=False,
    auto_update_switchblade=False, auto_continue=False, auto_run_commands=False, auto_local_backup=False,
    live_replies=False, super_harness=False)))
(data / "custom-ais.json").write_text(json.dumps([dict(id=PILOT, name="Orchid Pilot", model=PILOT,
    local=False, base_url="http://127.0.0.1:%d/v1" % server.server_port)]))
(data / "api-keys.json").write_text(json.dumps({PILOT: {"key": ticket}}))
command(str(binary), "new", INITIAL, "--folder", str(project), cwd=base, env=options)
folder = data / "conversations"
journal, = folder.glob("*.jsonl")
chat = journal.stem
require(str(UUID(chat)) == chat and not journal.read_text(), "Expected a single new conversation")


def meta():
    return json.loads(journal.with_suffix(".json").read_text())


def events():
    return [json.loads(line) for line in journal.read_text().splitlines()]


def check(title, previous=None):
    record = meta()
    require(record["id"] == chat and record["title"] == title and record["workspace"] == str(project),
            "Wrong conversation, title or workspace")
    revision = record.get("title_version")
    if title == INITIAL:
        require(revision is None, "Cancelled edit changed the revision")
    else:
        require(revision and revision["at"] > 0 and str(UUID(revision["id"])) == revision["id"],
                "Invalid title revision")
        if previous:
            require(previous["id"] != revision["id"] and previous["at"] < revision["at"], "Stale title revision")
    finished = title == AUTOMATIC
    settings = json.loads((data / "council.json").read_text())
    require(settings["members"] == [PILOT] and settings["default_access"] == "chat"
            and not settings["auto_run_commands"] and not settings["auto_continue"]
            and not settings.get("access"), "Changed pilot or access")
    require(list(folder.glob("*.jsonl")) == [journal] and not any(project.iterdir())
            and not failures and calls == ([PILOT] if finished else []), "Unexpected chat, project or model activity")
    rows = events()
    require(all(e["conversation"] == chat and not any(e.get(k) for k in
                ("requests", "add_ai", "harness", "attachments", "via", "source_event", "signal_group")) for e in rows),
            "Unexpected routing or side effects")
    messages = [e for e in rows if e["kind"] == "message"]
    notices = [e for e in rows if e["kind"] == "system" and "renamed the conversation" in e["text"]]
    require(all(e["kind"] in ("message", "system", "seen") for e in rows), "Unexpected work")
    if not finished:
        require(not messages and not notices, "Title edit sent a message or generated an agent notice")
    else:
        require(len(messages) == 2 and len(notices) == 1, "Missing or extra send, reply or rename log")
        ask, answer = messages
        notice, = notices
        require(ask["sender"] == "human" and ask["text"] == ASK and ask["to"] == [PILOT]
                and answer["sender"] == PILOT and answer["text"] == REPLY and answer.get("trigger") == ask["id"]
                and notice["sender"] == "consilium" and notice["text"] == NOTICE and notice.get("seen") == [ask["id"]]
                and ask["seq"] < answer["seq"] < notice["seq"], "Wrong request, TITLE reply or rename log")
    return revision, messages, notices


Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()
client = None


def until(label, read, seconds=30):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        require(client.poll() is None, "Desktop exited before " + label)
        for _ in range(64):
            if not context.pending():
                break
            context.iteration(False)
        try:
            result = read()
            if result:
                return result
        except (GLib.Error, json.JSONDecodeError):
            pass
        time.sleep(0.10)
    raise RuntimeError("Timed out waiting for " + label)


def locate():
    try:
        w = x("search", "--all", "--onlyvisible", "--pid", str(client.pid), "--name", "^Consilium$")
        return w if w.isdigit() else None
    except subprocess.CalledProcessError:
        return None


def children(item):
    for i in range(item.get_child_count()):
        part = item.get_child_at_index(i)
        if part:
            yield part


def walk(roots):
    stack = list(roots)
    for _ in range(3500):
        if not stack:
            return
        part = stack.pop()
        yield part
        stack.extend(reversed(list(children(part))))
    raise RuntimeError("Accessibility tree limit")


def controls():
    return walk(a for a in children(desktop) if a.get_process_id() == client.pid)


def norm(text):
    return "".join((text or "").casefold().split())


def value(part):
    api = part.get_text_iface()
    return (Atspi.Text.get_text(api, 0, -1) or "") if api else ""


def owned():
    require(x("getactivewindow") == window and x("getwindowpid", window) == str(client.pid),
            "Lost native window focus")


def key(*args):
    owned()
    x("key", "--clearmodifiers", "--delay", "0", *args)


def focused(part):
    return part.get_state_set().contains(Atspi.StateType.FOCUSED)


def title_button(title):
    found = [p for p in controls() if p.get_role_name() == "push button"
             and norm(p.get_name()) == norm("Rename conversation: " + title)]
    require(len(found) <= 1, "Ambiguous title control")
    return found[0] if found else None


def sidebar(title):
    return any(norm(p.get_name()).startswith("chatselection") and norm(title) in norm(p.get_name())
               for p in controls() if p.get_role_name() in ("combo box", "push button"))


def displayed(title, returned=False):
    def ready():
        button = title_button(title)
        return button and (not returned or focused(button)) and sidebar(title) and meta()["title"] == title
    until("title, Chat Selection and saved metadata for " + title, ready)
    print("Verified header, sidebar and metadata", title, "focus returned", returned)


def launch(title):
    global client, window
    client = subprocess.Popen([str(binary)], cwd=base, env=options, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    window = until("installed desktop", locate, 60)
    require(x("getwindowpid", window) == str(client.pid)
            and Path("/proc/%d/exe" % client.pid).resolve() == binary, "Wrong installed process")
    x("windowactivate", "--sync", window)
    displayed(title)


def close():
    key("alt+F4")
    require(client.wait(timeout=25) == 0, "Unexpected desktop exit")


def editing(title):
    return any(p.get_state_set().contains(Atspi.StateType.EDITABLE) and focused(p)
               and not p.get_state_set().contains(Atspi.StateType.MULTI_LINE) and value(p) == title
               for p in controls())


def edit(title, keyboard=False):
    owned()
    if keyboard:
        require(focused(title_button(title)), "Keyboard focus did not return to the title")
        key("Return")
    else:
        button = title_button(title)
        action = button.get_action_iface()
        require(action and action.get_n_actions() and action.do_action(0), "Cannot activate title")
    until("focused title editor", lambda: editing(title))


def replace_title(text, finish):
    key("ctrl+a")
    owned()
    x("type", "--clearmodifiers", "--delay", "12", text)
    until("exact title draft", lambda: editing(text))
    key(finish)


def request_title():
    def composer():
        matches = [p for p in controls() if p.get_state_set().contains(Atspi.StateType.EDITABLE)
                   and p.get_state_set().contains(Atspi.StateType.MULTI_LINE) and not value(p)]
        require(len(matches) <= 1, "Ambiguous composer")
        return matches[0] if matches else None
    until("available Orchid pilot", lambda: any("orchid" in norm(p.get_name() or value(p)) for p in controls()))
    box = until("empty chat composer", composer)
    owned()
    require(box.get_component_iface().grab_focus(), "Cannot focus composer")
    until("focused composer", lambda: focused(box))
    owned()
    x("type", "--clearmodifiers", "--delay", "15", ASK)
    until("one intact prompt", lambda: focused(box) and value(box) == ASK)
    key("Return")
    until("single pilot request", waiting.is_set, 45)


try:
    launch(INITIAL)
    check(INITIAL)
    edit(INITIAL)
    replace_title(CANCEL, "Escape")
    displayed(INITIAL, returned=True)
    check(INITIAL)
    edit(INITIAL, keyboard=True)
    replace_title(MANUAL, "Return")
    displayed(MANUAL, returned=True)
    human = check(MANUAL)
    close()
    require(check(MANUAL) == human, "Human rename changed on exit")
    launch(MANUAL)
    require(check(MANUAL) == human, "Human rename changed on restart")
    print("Escape and Enter verified. Human revision survived restart without a message or pilot call.")

    request_title()
    # Hold the reply until the editor has the old, untouched text. Committing
    # that text after the model rename must not overwrite the newer revision.
    edit(MANUAL)
    release.set()
    until("model title and logged change", lambda: meta()["title"] == AUTOMATIC and sidebar(AUTOMATIC)
          and any(e["text"] == NOTICE for e in events()), 45)
    automated = check(AUTOMATIC, human[0])
    require(editing(MANUAL), "Untouched title draft lost its text or focus")
    key("Return")
    displayed(AUTOMATIC, returned=True)
    require(check(AUTOMATIC) == automated, "Stale draft overwrote model rename")
    close()
    require(check(AUTOMATIC) == automated, "Agent receipt changed on exit")
    launch(AUTOMATIC)
    require(check(AUTOMATIC) == automated, "Agent receipt changed on restart")
    close()
    require(check(AUTOMATIC) == automated, "Changed final journal")
    print("Verified new TITLE revision and one rename log after restart. One user send, one scripted reply,",
          "zero project writes and three normal exits.")
except Exception:
    if client and client.poll() is None:
        try:
            print("Model calls", len(calls), "failed requests", len(failures),
                  "event kinds", [row["kind"] for row in events()][:12])
            for item in controls():
                name = norm(item.get_name())
                match = re.search(r"chatselection|renameconversation:|conversationtitle|willow|orchid", name)
                if match or item.get_state_set().contains(Atspi.StateType.EDITABLE):
                    print(item.get_role_name(), match.group() if match else "editable", "focused", focused(item))
        except (GLib.Error, json.JSONDecodeError):
            print("Native tree or journal in transition")
    raise
finally:
    release.set()
    if client and client.poll() is None:
        client.terminate()
        client.wait(timeout=10)
    server.shutdown()
    server.server_close()
    Atspi.exit()
