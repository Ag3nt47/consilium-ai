"""Two published Consilium instances, ephemeral PeerLink records and a scripted chat-only pilot.
This exercises the real linked-chat UI on one disposable Linux machine. It never pairs devices.
"""
import fcntl
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import secrets
import socket
import sqlite3
import subprocess
import sys
from threading import Thread
import time

import linked_cards as cards
import linked_poll as poll
import linked_recovery as recovery
import linked_request_check as request
import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def command(*args, **opts):
    return subprocess.check_output(args, text=True, timeout=15, **opts).strip()


def x(*args):
    return command("xdotool", *args)


base, node, mode = sys.argv[1:]
case = cards.Case(mode) if mode in cards.MODES else None
base = Path(base).resolve()
env = os.environ
require(env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
        and env.get("RUNNER_OS") == "Linux" and env.get("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai"
        and os.geteuid() != 0 and [name for _, name in socket.if_nameindex()] == ["lo"]
        and base.parent == Path(env["RUNNER_TEMP"]).resolve() and base.name.startswith("linked-harness-")
        and Path.home() == base / "home"
        and (case or mode in ("chat", "project", "request", "queued-project", "queued-access", "recovery", "poll"))
        and env.get("DISPLAY") and env.get("XAUTHORITY") and env.get("DBUS_SESSION_BUS_ADDRESS"),
        "Disposable loopback-only hosted runner required")
require(re.search(r"window id # 0x[1-9a-f]", command("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        and not re.search(r"0x[0-9a-f]+", command("xprop", "-root", "_NET_CLIENT_LIST")),
        "Expected an empty managed Xvfb display")
root = base / mode
root.mkdir()
project = root / "project"
project.mkdir()
workspace = str(project) if mode == "project" else None
binary = "/usr/bin/consilium"
checker = str(Path(__file__).with_name("linked-harness-check.mjs").resolve())
denial_trial = mode == "request"
hud_trial = mode == "poll" or case is not None
owner_pilot = denial_trial or hud_trial
recovery_trial = mode == "recovery"
queued_change = mode in ("queued-project", "queued-access")
# Only the synthetic access-change case starts with Read on empty Chat files.
# Restrict it to Chat before dispatch. The fixture never offers tools.
reviewed = "read" if mode == "queued-access" else "chat"
pilot = poll.PILOT if hud_trial else request.PILOT
source = request.SOURCE if denial_trial else "LH771-OWNER. Reply with OK only. No tools."
if hud_trial:
    source = case.ask if case else poll.SOURCE
draft = request.DRAFT if denial_trial else "LH771-DRAFT"
ticket = secrets.token_hex(16)
peer_key = secrets.token_hex(32)
calls = []
failures = []
apps = []
code = ""


class Pilot(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def send_json(self, body):
        data = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if hud_trial and self.path.startswith("/mirror-catalog"):
            failures.append(True)
        if self.path != "/v1/models":
            return self.send_error(404)
        self.send_json({"data": [{"id": pilot}]})

    def do_POST(self):
        try:
            require(not queued_change, "Blocked harness contacted the pilot")
            size = int(self.headers.get("Content-Length", "0"))
            require(0 < size < 1000000 and self.path == "/v1/chat/completions" and
                    self.headers.get("Authorization") == "Bearer " + ticket, "Unexpected fixture request")
            body = json.loads(self.rfile.read(size))
            prompt = "\n".join(row["content"] for row in body["messages"])
            require(body["model"] == pilot and draft not in prompt, "Wrong pilot or leaked draft")
            if hud_trial:
                answer = (case.reply if case else poll.reply)(len(calls), body["messages"][-1]["content"])
            elif denial_trial:
                require(not calls and source in prompt and request.DENIAL not in prompt, "Unexpected pilot turn")
                answer = request.REQUEST
            else:
                require(code and code in prompt and "Linden" in prompt and "LH771-OWNER" not in prompt,
                        "Wrong harness context")
                answer = "OK"
            calls.append(pilot)
            self.send_json({"choices": [{"message": {"role": "assistant", "content": answer}}],
                            "usage": {"prompt_tokens": 12, "completion_tokens": 1, "total_tokens": 13}})
        except Exception:
            failures.append(True)
            self.send_error(400)


def write(path, data):
    with path.open("x") as output:
        json.dump(data, output)


def profile(name, mirror):
    home = root / name
    home.mkdir()
    opts = {k: env[k] for k in ("DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "LANG", "PATH")}
    for key, folder in (("HOME", "home"), ("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "config"),
                        ("XDG_CACHE_HOME", "cache"), ("XDG_RUNTIME_DIR", "runtime"),
                        ("XDG_STATE_HOME", "state"), ("TMPDIR", "tmp"), ("CONSILIUM_DATA", "profile")):
        (home / folder).mkdir()
        opts[key] = str(home / folder)
    data = home / "profile"
    opts.update(GDK_BACKEND="x11", GTK_USE_PORTAL="0", WEBKIT_DISABLE_COMPOSITING_MODE="1",
                WEBKIT_DISABLE_DMABUF_RENDERER="1", CONSILIUM_SKILLS_DIR=str(data / "skills"),
                LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="1")
    with_pilot = not recovery_trial and (not mirror if owner_pilot else mirror)
    settings = dict(members=[pilot] if with_pilot else [], default_access="chat", auto_install_updates=False,
                    auto_update_agent_clis=False, auto_update_switchblade=False, auto_continue=False,
                    auto_run_commands=False, auto_local_backup=False, live_replies=False, super_harness=False)
    prefs = {"consilium.prefs": dict(autoUpdate=False, autoApplyUi=False, bingWallpaper=False, effects=False)}
    if mirror and with_pilot:
        settings["default_workspace"] = workspace
        settings["default_access"] = reviewed
        prefs["consilium.council-harnesses.v1"] = [dict(kind="custom", id="custom:linden", name="Linden",
                                                         agent=pilot, instructions="Reply OK. No tools.")]
    if with_pilot:
        write(data / "custom-ais.json", [dict(id=pilot, name="Orchid Pilot", model=pilot, local=False,
                                             base_url="http://127.0.0.1:%d/v1" % server.server_port)])
        write(data / "api-keys.json", {pilot: {"key": ticket}})
    elif hud_trial and mirror:
        write(data / "custom-ais.json", poll.mirror_catalog(server.server_port))
    write(data / "council.json", settings)
    storage = home / "data" / "io.github.ag3nt47.consilium" / "localstorage"
    storage.mkdir(parents=True)
    db = sqlite3.connect(storage / "tauri_localhost_0.localstorage")
    db.execute("CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL ON CONFLICT FAIL)")
    for key, value in prefs.items():
        db.execute("INSERT INTO ItemTable VALUES(?, ?)", (key, json.dumps(value).encode("utf-16le")))
    db.commit()
    db.close()
    return data, opts


def link(data, local, remote, routes):
    folder = data / "link"
    folder.mkdir(exist_ok=True)
    write(folder / "link.json", dict(enabled=True, node_id="node-" + local, name=local,
                                     peers=[dict(node_id="node-" + remote, name=remote, key=peer_key, addrs=routes)]))


def rows(data):
    for path in (data / "conversations").glob("*.jsonl"):
        if re.fullmatch("[0-9a-f-]{36}", path.stem):
            for line in path.read_text().splitlines():
                event = json.loads(line)
                require(event["conversation"] == path.stem, "Journal filed under the wrong chat")
                yield event


def meta(data, chat):
    return json.loads((data / "conversations" / (chat + ".json")).read_text())


def owner_check():
    result = command(node, checker, "owner", owner, owner_id)
    require(re.fullmatch(r"Owner journal matches\. Trial code LH771-RUN-[0-9a-f]{20}", result), "Owner check failed")
    return result.split()[-1]


def until(label, read, seconds=35):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        require(all(app.poll() is None for app in apps), "Desktop exited before " + label)
        require(not failures, "Pilot rejected an unexpected request")
        for _ in range(64):
            if not context.pending():
                break
            context.iteration(False)
        try:
            result = read()
            if result:
                return result
        except (GLib.Error, json.JSONDecodeError, FileNotFoundError):
            pass
        time.sleep(0.2)
    raise RuntimeError("Timed out waiting for " + label)


def launch(data, options):
    app = subprocess.Popen([binary], cwd=data.parent, env=options, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    apps.append(app)

    def locate():
        try:
            return x("search", "--all", "--onlyvisible", "--pid", str(app.pid), "--name", "^Consilium$")
        except subprocess.CalledProcessError:
            return None

    window = until("installed window", locate, 60)
    require(window.isdigit() and x("getwindowpid", window) == str(app.pid)
            and Path("/proc/%d/exe" % app.pid).resolve() == Path(binary), "Wrong installed window")
    return app, window


def children(item):
    for i in range(item.get_child_count()):
        part = item.get_child_at_index(i)
        if part:
            yield part


def controls():
    stack = [a for a in children(desktop) if a.get_process_id() == client.pid]
    for _ in range(3500):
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
    fields = []
    for part in controls():
        fields.extend((part.get_name(), value(part)))
    combined = "".join(norm(field) for field in fields)
    return all(norm(item) in combined for item in labels)


def owned():
    require(x("getactivewindow") == window and x("getwindowpid", window) == str(client.pid),
            "Lost focus on the linked desktop")


def activate(label, pattern):
    def locate():
        matches = []
        for part in controls():
            if "button" not in part.get_role_name() and "menu item" not in part.get_role_name() and not part.get_state_set().contains(Atspi.StateType.FOCUSABLE):
                continue
            name = norm(part.get_name() or value(part))
            if re.fullmatch(pattern, name) and part.get_state_set().contains(Atspi.StateType.ENABLED):
                matches.append(part)
        require(len(matches) <= 1, "Ambiguous control for " + label)
        return matches[0] if matches else None

    part = until(label, locate)
    owned()
    action = part.get_action_iface()
    require(action and action.get_n_actions() and action.do_action(0), "Cannot activate " + label)
    print("Activated", label)
    time.sleep(0.4)


def field(label, original, wanted):
    def locate():
        items = [p for p in controls() if p.get_state_set().contains(Atspi.StateType.EDITABLE)
                 and p.get_state_set().contains(Atspi.StateType.MULTI_LINE) and value(p) == original]
        require(len(items) <= 1, "Ambiguous input for " + label)
        return items[0] if items else None

    part = until(label, locate)
    owned()
    require(part.get_component_iface().grab_focus(), "Cannot focus " + label)
    until("focused " + label, lambda: part.get_state_set().contains(Atspi.StateType.FOCUSED), 6)
    owned()
    x("type", "--delay", "20", wanted)
    until("exact " + label, lambda: value(part) == wanted)
    return part


def run_id():
    requests = [row for row in rows(linked) if row.get("harness")]
    require(len(requests) <= 1, "Multiple harness submissions")
    if not requests:
        return None
    ask = requests[0]
    answers = [r for r in rows(linked) if r.get("trigger") == ask["id"] and r["kind"] == "message"]
    if not answers:
        return None
    chat = ask["conversation"]
    binding = json.dumps(["local-harness-v1", chat, pilot, workspace, "chat"], separators=(",", ":"))
    require(ask.get("harness_scope") == sha256(binding.encode()).hexdigest() and ask["to"] == [pilot]
            and meta(linked, chat).get("workspace") == workspace and len(answers) == 1
            and answers[0]["sender"] == pilot and answers[0]["text"] == "OK", "Incorrect launch or reply")
    return chat


def switches():
    folder = linked / "conversations"
    saved = folder / "switched-off.json"
    changes = json.loads(saved.read_text()) if saved.exists() else {}
    return {key: changes.get(key) for key in (mirror_id, "host-on:" + mirror_id, "host-off:" + mirror_id)}


def check_sources():
    return [[row for row in rows(data) if row["conversation"] == chat] for data, chat in
            ((owner, owner_id), (linked, mirror_id))]


def listening():
    with socket.socket() as s:
        s.settimeout(0.3)
        return s.connect_ex(("127.0.0.1", 8470)) == 0


def queued_request():
    requests = [event for event in rows(linked) if event.get("harness")]
    require(len(requests) <= 1, "Multiple queued requests")
    if not requests:
        return None
    ask = requests[0]
    chat = ask["conversation"]
    binding = json.dumps(["local-harness-v1", chat, pilot, None, reviewed], separators=(",", ":"))
    require(ask.get("harness_scope") == sha256(binding.encode()).hexdigest() and ask["to"] == [pilot]
            and meta(linked, chat).get("workspace") is None, "Wrong queued launch settings")
    return ask


def check_blocked(ask):
    require(not calls and not failures and not any(project.iterdir()), "Unexpected pilot or project activity")
    require(queued_request() == ask, "Queued request changed")
    events = [e for e in rows(linked) if e["conversation"] == ask["conversation"]]
    errors = [e for e in events if e["kind"] == "error"]
    require([e for e in events if e["kind"] == "message"] == [ask]
            and not any(e.get("requests") for e in events), "Unexpected answer or approval request")
    if not errors:
        return False
    require(len(errors) == 1 and errors[0]["sender"] == pilot and errors[0].get("trigger") == ask["id"]
            and errors[0]["text"].endswith("The harness project or pilot access changed. Check Settings and start a new run."),
            "Expected one settings error for this exact request")
    return True


def submit_queued():
    # Hold only this fixture's CLI maintenance lease. The installed engine retries
    # a shared open every 250 ms before its final launch-scope check.
    lock = Path(right["XDG_DATA_HOME"]) / "io.github.ag3nt47.consilium/cli-maintenance/maintenance.lock"
    lock.parent.mkdir(exist_ok=True)
    with lock.open("a+b") as lease:
        fcntl.flock(lease, fcntl.LOCK_EX | fcntl.LOCK_NB)
        activate("Run in new local chat", "runinnewlocalchat")
        ask = until("queued harness request", queued_request)
        for _ in range(2):
            subprocess.run(["inotifywait", "-qq", "-e", "open", "-t", "30", lock], check=True, timeout=35)
        require(not check_blocked(ask), "Error before changing Settings")
        result = command(node, checker, "linked", linked, mirror_id, ask["conversation"], code, "chat")
        require(result.startswith("Linked journals match."), "Queued linked journal check failed")
        path = linked / "council.json"
        settings = json.loads(path.read_text())
        require(settings.get("default_workspace") is None and settings["default_access"] == reviewed
                and not settings.get("access", {}), "Unexpected initial launch settings")
        if mode == "queued-project":
            settings["default_workspace"] = str(project)
        else:
            settings["access"] = {pilot: "chat"}
        pending = path.with_suffix(".pending")
        write(pending, settings)
        pending.replace(path)
        require(not check_blocked(ask), "Error before releasing the maintenance lease")
        print(mode, "verified queued request, repeated lease attempts and changed fixture settings")
    until("specific settings refusal", lambda: check_blocked(ask))
    return ask


def wait_for_startup():
    # startup_check::run writes its report to the newest local conversation
    # after at least ten seconds. Wait for that exact event before selecting
    # the mirror or taking the immutable source snapshots.
    initial = check_sources()
    def startup(row):
        return (row["kind"] == "system" and row["sender"] == "consilium"
                and row["text"].startswith("Startup check on ") and not row.get("requests")
                and not row.get("to") and not row.get("harness") and code not in row["text"]
                and draft not in row["text"])

    until("owner startup check", lambda: any(startup(row) for row in check_sources()[0]), 85)
    current = check_sources()
    require(current[0][:len(initial[0])] == initial[0] and current[1] == initial[1]
            and all(startup(row) for row in current[0][len(initial[0]):])
            and sum(map(startup, current[0])) == 1 and owner_check() == code,
            "Unexpected activity before the harness trial")
    print("Verified the idle owner startup report before selecting the mirror")


def prepare_recovery_owner():
    # Each installed window has its own selection. Finish switching the owner
    # before the receiver's append lock starts the filing-stall trial.
    require(client is host and window == other and owner_id != mirror_id, "Expected the original owner")
    original = meta(owner, owner_id)
    require(original["id"] == owner_id and original["title"] == "Lighthouse fixture"
            and not original.get("mirrored_at") and owner_check() == code, "Wrong owner conversation")
    before = check_sources()
    x("windowactivate", "--sync", window)
    owned()
    until("owner Chat Selection", lambda: visible("Chat Selection"))
    if not visible(source):
        activate("owner Chat Selection", "chatselection.*")
        # A shared chat's accessible name can append a period and its sync description.
        activate("original owner chat", re.escape(norm(original["title"])) + r"(?:\..*)?")
    until("original owner source before filing guard", lambda: visible(source))
    owned()
    require(check_sources() == before and owner_check() == code, "Selection changed a source journal")
    print("Verified original owner chat and unchanged journals before the filing guard")


def send_unaddressed(text):
    # The active client for this part is the owner. Neither profile has a pilot.
    x("windowactivate", "--sync", window)
    until("original chat on owner", lambda: visible(source))
    field("owner message", "", text)
    owned()
    x("key", "Return")
    until("owner journal append", lambda: any(r["text"] == text for r in rows(owner)))


def run_harness():
    before = check_sources()
    original_switches = switches()
    require(not any(r.get("requests") for chat in before for r in chat), "Unexpected approval in the source")
    field("unsent composer draft", "", draft)
    activate("Add", "addanai,deviceorharness")
    # WebKitGTK includes the button's <small> description in its accessible name.
    activate("Add New Harnesses", "(?:🧰)?addnewharnesses"
             "(?:addaworkfloworapptothecouncilandchooseacloudorlocalaitorunit\\.)?")
    activate("Linden fixture", "linden(orchidpilot)?")
    destination = ["Default project", workspace] if workspace else ["Without a default project, Chat files"]
    until("displayed pilot, access and folder", lambda: visible("Another computer owns this chat",
          "Assigned to Orchid Pilot", "Pilot setting", "Read project" if reviewed == "read" else "Chat only", *destination))
    print("Verified displayed destination, assigned pilot and access", reviewed)
    field("harness task", "", code + ". Reply with OK only. No tools.")
    if queued_change:
        ask = submit_queued()
    else:
        activate("Run in new local chat", "runinnewlocalchat")
        run = until("new local request and pilot reply", run_id, 60)
    until("preserved draft", lambda: any(p.get_state_set().contains(Atspi.StateType.EDITABLE)
          and value(p) == draft for p in controls()))
    time.sleep(5)
    after = check_sources()
    for side, expected, observed in zip(("owner", "mirror"), before, after):
        if observed != expected:
            # Never log profile contents, message text, paths, IDs or credentials.
            print(side, "original events", len(expected), "current events", len(observed),
                  "new event kinds", [row["kind"] for row in observed if row not in expected])
            raise RuntimeError(side + " source journal changed")
    require(switches() == original_switches, "Mirror switches changed")
    until("original source still displayed", lambda: visible(source), 10)
    until("unsent draft still displayed", lambda: any(p.get_state_set().contains(Atspi.StateType.EDITABLE)
          and value(p) == draft for p in controls()), 10)
    if queued_change:
        require(check_blocked(ask) and owner_check() == code, "Queued refusal changed")
        print(mode, "verified one settings refusal, no pilot turn, preserved draft and unchanged sources")
        return ask
    require(run_id() == run and calls == [pilot] and not failures and not any(project.iterdir()),
            "Unexpected provider or project activity")
    result = command(node, checker, "linked", linked, mirror_id, run, code, mode, "--require-reply")
    require(result.startswith("Linked journals and pilot reply match.") and owner_check() == code,
            "Final linked or owner check failed")
    print(mode, "passed owner, linked --require-reply and owner recheck. One request, one reply, unchanged draft and sources.")


def check_request(decided):
    require(not any(project.iterdir()) and calls == [pilot] and not failures, "Unexpected project or pilot activity")
    for profile_path, expected in ((owner, [pilot]), (linked, [])):
        config = json.loads((profile_path / "council.json").read_text())
        require(config["members"] == expected and config["default_access"] == "chat"
                and not config["auto_run_commands"] and not config["auto_continue"]
                and not config.get("access", {}), "Unexpected pilot access or automation")
    return request.check(list(rows(owner)), list(rows(linked)), owner_id, mirror_id, decided=decided)


def settled(decision):
    checkpoint = json.loads((linked / "link" / "mirrors.json").read_text())
    return request.confirmed(checkpoint, owner_id, mirror_id, decision)


def start_hud(options):
    folder = root / "hud"
    folder.mkdir()
    options["AURELIA_HOME"] = str(folder)
    driver = Path(cards.__file__ if case else poll.__file__).resolve()
    hud = subprocess.Popen([base / "venv/bin/python", "-I", "-u", driver], cwd=root,
                           env=dict(options, QT_QPA_PLATFORM="xcb"))
    apps.append(hud)
    file = folder / "scene-bus.json"
    info = until("installed Aurelia discovery", lambda: json.loads(file.read_text()), 35)
    require(info["url"] == "ws://127.0.0.1:8765" and info["pid"] == hud.pid
            and info["protocol"] == "aurelia.scene/1" and info["token"], "Wrong local HUD bus")
    print("Verified the installed HUD process owns the mirror's scene bus")
    return hud


def check_hud(finished):
    turns = 3 if not case else 2 if case.ack else 1
    require(not any(project.iterdir()) and calls == [pilot] * (turns if finished else 1) and not failures,
            "Unexpected project or pilot activity")
    for data, members in ((owner, [pilot]), (linked, [])):
        settings = json.loads((data / "council.json").read_text())
        require(settings["members"] == members and settings["default_access"] == "chat"
                and not settings["auto_run_commands"] and not settings["auto_continue"]
                and not settings.get("access"), "Unexpected pilot or grant")
    poll.check_catalog(linked, server.server_port)
    result = poll.check(rows(owner), rows(linked), owner_id, mirror_id, finished=finished, case=case)
    if finished:
        require(all(settled(event["id"]) for event in result[1][2::2]), "Unconfirmed mirror action")
    return result


def run_hud():
    first, title = (case.card, case.title) if case else (poll.card(1), poll.TITLE)
    until("imported card", lambda: any(e["text"] == first for e in rows(linked)))
    if not case:
        until("rendered mirror poll", lambda: visible(poll.TITLE, poll.QUESTIONS[1][0]))
    # Chat history can arrive before the 1.5 s heartbeat that advertises the
    # owner's pilot. Allow two periods before the single, non-retried click.
    time.sleep(3.2)
    initial = check_hud(False)
    print("Verified mirror catalog with no API keys or council members")
    (root / "present").touch(exist_ok=False)
    activate("Show on HUD", norm("Show " + title + " on the Aurelia HUD"))
    if case:
        until("exposed native " + case.kind, lambda: (root / "observed").exists(), 35)
    else:
        until("first HUD vote in mirror", lambda: any(e["text"].startswith(poll.PREFIX) for e in rows(linked)), 30)
        print("Recorded the first HUD vote in the mirror")
        until("second poll from owner", lambda: any(e["text"] == poll.card(2) for e in rows(owner)), 40)
        print("Verified second poll from the owner")
        until("second native vote", lambda: (root / "voted").exists(), 35)
    ack = case.ack if case else poll.ACK
    if ack:
        until("mirrored acknowledgment", lambda: any(e["text"] == ack for e in rows(linked)), 50)
        actions = [e["id"] for e in rows(linked) if e["kind"] == "message" and e["text"].startswith(poll.PREFIX)]
        require(len(actions) == (1 if case else 2), "Missing or extra linked actions")
        until("confirmed owner echoes", lambda: all(settled(event) for event in actions), 45)
    time.sleep(4)
    final = check_hud(True)
    require(all(after[:2] == before for before, after in zip(initial, final)), "Original card changed")
    if not case:
        print("Confirmed both votes in display order, original owner events, distinct mirror events and owner replies.")
    return final


def denial_button():
    matches = []
    for part in controls():
        if "button" not in part.get_role_name() or norm(part.get_name()) != "denythisrequest":
            continue
        # The duplicate shortcut in the Waiting requests tray is never a target.
        parent = part.get_parent()
        for _ in range(32):
            if not parent or norm(parent.get_name()) == "waitingrequests":
                break
            if norm(parent.get_name()) == "conversationandexplainability":
                if part.get_state_set().contains(Atspi.StateType.ENABLED):
                    matches.append(part)
                break
            parent = parent.get_parent()
    require(len(matches) <= 1, "Ambiguous denial in the mirrored transcript")
    return matches[0] if matches else None


def run_denial():
    until("imported REQUEST", lambda: any(e["text"] == request.REQUEST for e in rows(linked)))
    until("mirrored question", lambda: visible(request.QUESTION))
    check_request(False)
    field("unsent composer draft", "", draft)
    button = until("Deny this request in the linked transcript", denial_button)
    check_request(False)
    owned()
    action = button.get_action_iface()
    require(action and action.get_n_actions() and action.do_action(0), "Deny action was unavailable")
    print("Activated Deny once in the mirror")
    until("owner journal decision", lambda: any(e["text"] == request.DENIAL for e in rows(owner)), 60)
    decision = check_request(True)
    until("confirmed owner echo", lambda: settled(decision), 70)
    until("resolved mirror card", lambda: visible(request.DENIAL) and denial_button() is None)
    until("preserved unsent draft", lambda: any(p.get_state_set().contains(Atspi.StateType.EDITABLE)
          and value(p) == draft for p in controls()))
    time.sleep(7)
    require(check_request(True) == decision and settled(decision), "Decision changed during the quiet period")
    print("Verified original ask, copied REQUEST, exact mirror denial source, receipt and preserved draft")
    return decision


os.umask(0o077)
server = ThreadingHTTPServer(("127.0.0.1", 0), Pilot)
Thread(target=server.serve_forever, daemon=True).start()
Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()
try:
    print("Starting isolated", mode, "trial")
    owner, left = profile("left", False)
    linked, right = profile("right", True)
    if owner_pilot:
        command(binary, "new", "Lighthouse fixture", "--folder", project, cwd=owner.parent, env=left)
        # The installed CLI creates the original ask and tool-free reply before any link exists.
        subprocess.run([binary, "ask", source], cwd=owner.parent, env=left, check=True, timeout=60,
                       stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    else:
        command(binary, "new", "Lighthouse fixture", cwd=owner.parent, env=left)
        command(binary, "say", source, cwd=owner.parent, env=left)
    owner_id, = [r["conversation"] for r in rows(owner) if r["sender"] == "human" and r["text"] == source]
    if owner_pilot:
        require(meta(owner, owner_id).get("workspace") == str(project) and calls == [pilot] and not failures,
                "Expected one chat-only pilot turn in the disposable project")
        if hud_trial:
            poll.messages(list(rows(owner)), owner_id, False, case)
            print("Verified installed owner ask and one scripted card")
        else:
            request.messages(list(rows(owner)), owner_id, False)
            print("Verified installed owner ask and one scripted REQUEST")
    else:
        code = owner_check()
    link(owner, "blue", "amber", [])
    link(linked, "amber", "blue", ["127.0.0.1:8470"])
    host, other = launch(owner, left)
    until("owner listener", listening)
    if hud_trial:
        hud = start_hud(right)
    client, window = launch(linked, right)
    print("Verified two separate processes of the installed release and initial owner journal")
    mirror_id = until("imported owner message", lambda: next((r["conversation"] for r in rows(linked)
                      if r["sender"] == "human" and r["text"] == source and r.get("source_event")), None), 70)
    mirror = meta(linked, mirror_id)
    require(mirror.get("mirrored_at") and owner_id != mirror_id, "Missing linked origin")
    print("Verified PeerLink delivery into a distinct mirror")
    x("windowactivate", "--sync", window)
    until("linked desktop controls", lambda: visible("Chat Selection"))
    if not owner_pilot:
        wait_for_startup()
        mirror = meta(linked, mirror_id)
    if not visible(source):
        activate("Chat Selection", "chatselection.*")
        activate("imported chat", re.escape(norm(mirror["title"])) + ".*")
    until("mirrored source displayed", lambda: visible(source))
    closing = [(client, window), (host, other)]
    if recovery_trial:
        receiver = client
        client, window = host, other
        prepare_recovery_owner()
        # The guard must retire the receiver itself. Keep monitoring the owner.
        closing = [(host, other)]
        apps.remove(receiver)
        try:
            evidence = recovery.run(owner, linked, owner_id, mirror_id, source, node, receiver,
                                    rows, send_unaddressed, until, x)
        finally:
            apps.append(receiver)
    elif hud_trial:
        evidence = run_hud()
    elif denial_trial:
        decision = run_denial()
    else:
        queued = run_harness()
    for app, win in closing:
        x("windowactivate", "--sync", win)
        require(x("getwindowpid", win) == str(app.pid) and x("getactivewindow") == win, "Wrong quit target")
        x("key", "alt+F4")
        require(app.wait(timeout=25) == 0, "Unexpected app exit")
    if recovery_trial:
        require(not calls and not failures and not any(project.iterdir()), "Unexpected provider or project activity")
        require(recovery.checked(rows(owner), rows(linked), owner_id, mirror_id, source) == evidence,
                "Messages changed during shutdown")
        print("Post-exit checks passed. Four human messages per journal and zero pilot calls.")
    if hud_trial:
        (root / "finish").touch(exist_ok=False)
        require(hud.wait(timeout=15) == 0 and not (root / "hud" / "scene-bus.json").exists(), "HUD shutdown failed")
        require(check_hud(True) == evidence, "HUD receipts changed on exit")
        if case:
            result = "one linked " + case.answer()["action"] + " and owner acknowledgment" if case.ack else "no actions"
            print("Post-exit checks passed.", case.kind, result, len(calls), "owner turns, no project writes, normal exits.")
        else:
            print("Post-exit checks passed. Two linked votes, three owner turns, no project writes, normal exits.")
    if queued_change:
        require(check_blocked(queued), "Queued refusal changed after shutdown")
        print(mode, "post-exit checks passed")
    if denial_trial:
        require(check_request(True) == decision and settled(decision), "Decision changed after shutdown")
        print("Post-exit verification passed. One denial per journal, one pilot turn, empty project.")
except Exception:
    if "client" in globals() and client.poll() is None:
        try:
            items = list(controls())
            print("Accessible nodes", len(items), "completion count", len(calls))
            for item in items:
                name = norm(item.get_name())
                match = re.search("chatselection|lighthouse|addnewharness|addanai|linden|runinnewlocalchat|orchidpilot"
                                  "|aiunavailable|couldn’tstarttheharness|chooseapilot|nocouncilaiisready|pilotsetting"
                                  "|denythisrequest|approvethisrequest|waitingrequests|denied|fixturenote"
                                  "|onthehud|aurelia|orchidreport|hud|unavailable|anothercomputerowns|assignedto"
                                  "|chatonly|defaultproject|addaharnesstothecouncil",
                                  name + norm(value(item)))
                if match:
                    print(item.get_role_name(), match.group(0), "label length", len(name),
                          "enabled", item.get_state_set().contains(Atspi.StateType.ENABLED))
                if item.get_state_set().contains(Atspi.StateType.EDITABLE):
                    print("Editable", item.get_role_name(), "multiline",
                          item.get_state_set().contains(Atspi.StateType.MULTI_LINE))
        except GLib.Error:
            print("Accessibility tree retired")
    raise
finally:
    for app in reversed(apps):
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)
    server.shutdown()
    server.server_close()
    Atspi.exit()
