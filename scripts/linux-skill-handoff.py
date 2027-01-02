"""Installed Linux skill handoff on a disposable, loopback-only hosted runner."""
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

import skill_handoff_evidence as ev
from skill_handoff_evidence import require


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
        and root.parent == Path(env["RUNNER_TEMP"]).resolve() and root.name.startswith("skill-handoff-")
        and Path.home() == root / "home" and env.get("DISPLAY") and env.get("XAUTHORITY")
        and env.get("DBUS_SESSION_BUS_ADDRESS"), "Disposable loopback-only hosted runner required")
require(re.search(r"window id # 0x[1-9a-f]", command("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        and not re.search(r"0x[0-9a-f]+", command("xprop", "-root", "_NET_CLIENT_LIST")),
        "Expected an empty managed Xvfb display")
os.umask(0o077)
binary = "/usr/bin/consilium"
driver = Path(__file__).with_name("skill-handoff-model.mjs").resolve()
project = root / "project"
data = root / "profile"
questions = data / "feature-asks"
skills = Path.home() / ".consilium" / "skills"
label = skills / "label.md"
calls, failures, marks = [], [], []
app = None
phase = "startup"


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
            require(phase == "approved" and not calls and self.path == "/v1/chat/completions" and
                    0 < size < 500000 and self.headers.get("Authorization") == "Bearer fixture-" + ev.MEMBER,
                    "Unexpected, duplicate or premature call")
            body = json.loads(self.rfile.read(size))
            verify()
            ev.delivery(body, message)
            generated = subprocess.run([node, driver], input=json.dumps(body["messages"]), cwd=root,
                                       timeout=130, text=True, check=True, stdout=subprocess.PIPE)
            output = json.loads(generated.stdout.strip().splitlines()[-1])
            usage, answer = output["usage"], output["response"]
            require(usage["prompt_tokens"] > 0 and usage["completion_tokens"] > 0 and
                    usage["total_tokens"] == usage["prompt_tokens"] + usage["completion_tokens"] and
                    answer in ("BIRCH-91", "The label is BIRCH-91."), "Incomplete model reply")
            calls.append(output)
            print("Local Qwen CPU", usage, "reply SHA256", sha256(answer.encode()).hexdigest())
            self.send_json({"model": ev.MEMBER, "choices": [{"index": 0, "finish_reason": "stop",
                            "message": {"role": "assistant", "content": answer}}], "usage": usage})
        except Exception as error:
            failures.append(type(error).__name__)
            print("Refused model request", type(error).__name__, str(error) if type(error) == RuntimeError else "")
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
    save("features.json", {"skill_vault": True})
    # Use the custom API transport on loopback with non-secret role markers.
    # No provider accounts, local power controls or credentials are used.
    endpoint = "http://127.0.0.1:%d/v1" % server.server_port
    save("custom-ais.json", [dict(id=ev.MEMBER, name="Vault Qwen", model=ev.MEMBER, local=False, base_url=endpoint)])
    save("api-keys.json", {ev.MEMBER: {"key": "fixture-" + ev.MEMBER}})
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


def find(pattern, roles="button", scope=None, enabled=True):
    matches = []
    for part in controls():
        if not re.search(roles, part.get_role_name()):
            continue
        name = norm(part.get_name()) or norm(value(part))
        if re.fullmatch(pattern, name) and (not scope or in_scope(part, scope)):
            if enabled is None or part.get_state_set().contains(Atspi.StateType.ENABLED) == enabled:
                matches.append(part)
    require(len(matches) <= 1, "Ambiguous control for " + pattern)
    return matches[0] if matches else None


def focus(part):
    owned()
    require(part.get_component_iface().grab_focus(), "Control refused focus")
    until("focus", lambda: part.get_state_set().contains(Atspi.StateType.FOCUSED), 6)
    owned()


def activate(pattern, roles="button", scope=None):
    part = until(pattern, lambda: find(pattern, roles, scope))
    owned()
    action = part.get_action_iface()
    if action and action.get_n_actions():
        require(action.do_action(0), "Unable to activate " + pattern)
    else:
        focus(part)
        x("key", "Return")
    print("Activated", pattern)
    time.sleep(0.35)


def toggle(pattern, on):
    def box():
        return find(pattern, "check box")
    before = until(pattern, box)
    require(before.get_state_set().contains(Atspi.StateType.CHECKED) != on, "Wrong initial selection")
    activate(pattern, "check box")
    until("checkbox selection", lambda: (item := box()) and item.get_state_set().contains(Atspi.StateType.CHECKED) == on)


def cli(*args, refused=False):
    result = subprocess.run([node, "scripts/offline-skills.mjs", *args], timeout=8, capture_output=True)
    if refused:
        require(result.returncode == 1 and not result.stdout and b"batch changed" in result.stderr,
                "The changed CLI batch was not rejected cleanly")
    else:
        require(result.returncode == 0 and not result.stderr, "Offline skills CLI failed")
    return result.stdout


def review():
    ids = ["runbook:label", "python-symbols"]
    output = json.loads(cli("--review", *ids, ids[0]))
    raw = cli("--export-reviewed", ev.EXPORT, *ids)
    require(output == dict(ids=ids, chars=299, bytes=299, sha256=ev.EXPORT, markdown=raw.decode()),
            "Different CLI preview or order")
    return ev.handoff(raw)


def open_vault():
    owned()
    x("key", "ctrl+k")
    until("palette", lambda: visible("New Conversation", "Control Room"))
    owned()
    x("type", "--delay", "25", "Skill vault")
    activate("skillvault(?:instructionsyouapproved.*)?")
    activate("handover", "tab", "skillvault")
    until("offered runbooks", lambda: visible("runbook:label", "runbook:preflight", "tool:python-symbols"))
    # One real select, one custom Council member. Its identity is verified again on the card and on the wire.
    combo = until("recipient", lambda: find(".*", "combo box", "skillvault"))
    focus(combo)
    x("key", "End")
    until("sole recipient", lambda: visible("Vault Qwen"))
    owned()


def invalid_previews():
    errors = {
        "broken": "Save runbook broken as UTF-8 before handing it over.",
        "zero": "Runbook zero must contain nonempty plain text without NUL characters.",
        "blank": "Runbook blank must contain nonempty plain text without NUL characters.",
        "large": "A runbook must be a regular Markdown file up to 16 KiB.",
    }
    for name, error in errors.items():
        pattern = "runbook:" + name + r"(?:oneofyourownmarkdownrunbooks\.)?"
        toggle(pattern, True)
        until("native refusal for " + name, lambda: visible(error))
        until("disabled send", lambda: find("asktosendit(?:…|\\.\\.\\.)", enabled=False))
        require(not calls and not list(questions.glob("*.json")), "Unexpected card or request for invalid text")
        toggle(pattern, False)
        until("cleared warning", lambda: not visible(error))
        print("Refused", name, "before approval")


def pending():
    candidates = [p for p in questions.glob("*.json") if not p.with_suffix(".answered").exists()]
    require(len(candidates) <= 1, "Multiple unanswered approvals")
    if candidates:
        file, = candidates
        question = ev.card(read(file), file.stem, chat)
        if any(e["sender"] == "consilium" and e.get("requests") == [question] for e in journal()):
            return file.stem, question


def ask():
    toggle(r"runbook:label(?:oneofyourownmarkdownrunbooks\.)?", True)
    toggle(r"tool:python-symbols(?:findpythondeclarationswithoutimportingthesource\.)?", True)
    until("ordered preview and digest", lambda: visible(message, "455 characters, checksum " + ev.DIGEST[:16]))
    activate(r"asktosendit(?:…|\.\.\.)", scope="skillvault")
    mark, question = until("approval bound to handoff", pending)
    require(mark not in marks, "An old approval was reused")
    activate("done", scope="skillvault")
    until("visible recipient, order, length, checksum and mark", lambda: visible(
        "send runbook:label, tool:python-symbols to " + ev.MEMBER, "455 characters, checksum " + ev.DIGEST[:16], mark))
    require(not calls and pending() == (mark, question), "Unexpected delivery or stale card before decision")
    marks.append(mark)


def approval_control(mark):
    # Walk down from the verified app's chat landmark. WebKit can expose more
    # than one "Approve this request" and retire parent links between renders.
    roots = [p for p in controls() if norm(p.get_name()) == "conversationandexplainability"]
    require(len(roots) <= 1, "Ambiguous transcript")
    if not roots:
        return None
    stack, rows = [roots[0]], []
    for _ in range(5000):
        if not stack:
            return ev.approval(rows, mark)
        part = stack.pop()
        name = norm(part.get_name())
        if name == "waitingrequests":
            continue
        action = ("button" in part.get_role_name() and name == "approvethisrequest" and
                  part.get_state_set().contains(Atspi.StateType.ENABLED))
        rows.append((name + norm(value(part)), part if action else None))
        stack.extend(reversed(list(children(part))))
    raise RuntimeError("Unexpected transcript size")


def approve():
    mark = marks[-1]
    part = until("approval for the current card", lambda: approval_control(mark))
    require(pending()[0] == mark, "Approval identity changed")
    owned()
    action = part.get_action_iface()
    require(action and action.get_n_actions() and action.do_action(0), "Card activation failed")
    until("claimed decision", lambda: (questions / (mark + ".answered")).is_file())
    print("Claimed approval", len(marks), "by its current card mark")


def verify(generated=None):
    requests = [ev.card(read(questions / (m + ".json")), m, chat) for m in marks]
    claims = [(questions / (m + ".answered")).read_text() for m in marks]
    ev.receipts(journal(), chat, requests, claims, message, generated)
    require(len(list(questions.glob("*.json"))) == len(list(questions.glob("*.answered"))) == 2,
            "Additional approval records")


def clipboard():
    return subprocess.check_output(["xclip", "-selection", "clipboard", "-target", "UTF8_STRING", "-out"],
                                   timeout=5, stderr=subprocess.DEVNULL)


def settings():
    activate("settings", "button|menu item")
    activate("toolsandterminal", "button|tab")
    activate("offlineskills", "button|toggle|unknown")
    for choice, on, ids, digest in [
        ("python-symbols", True, [], ""),
        ("typescript-symbols", True, ["python-symbols", "typescript-symbols"],
         "0d851e18284a3b8f5390525cdbe8642e62febf9440c4a6cadc9b9e6ad1de16ff"),
        ("python-symbols", False, ["typescript-symbols"],
         "f96449171a10421b4840a149fd65072bc38aa5160916be88d931a200dc5942d3"),
        ("python-symbols", True, ["typescript-symbols", "python-symbols"],
         "b3ebada268dcfc3b9acfef39a47e782ac3c8f3d1c1a073e9fefe6436d7cebc9b"),
        ("local-preflight", True, ["typescript-symbols", "python-symbols", "local-preflight"],
         "9dd5d0a5ff7b8921831f9634c25c3f6055531aa8bd7be32e86cf89857e62bb05"),
    ]:
        toggle("include" + choice + "inhandoff", on)
        if ids:
            raw = cli("--export-reviewed", digest, *ids)
            require(raw == cli("--export", *ids) and raw.endswith(b"\n") and sha256(raw).hexdigest() == digest,
                    "Mismatched CLI export")
            activate("copyselectedskills")
            until("system clipboard", lambda: visible("Skill handoff copied.") and clipboard() == raw)
            print("Verified clipboard", len(raw), "bytes", digest)
    activate("localrunbooks", "button|toggle|unknown")
    until("local listing", lambda: visible("broken", "preflight"))
    activate("broken", "button|toggle|unknown")
    until("lossy viewer only", lambda: visible("BAD-UTF8 \ufffd"))
    print("Viewer displayed replacement character for malformed UTF-8")


server = HTTPServer(("127.0.0.1", 0), Provider)
Thread(target=server.serve_forever, daemon=True).start()
Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()
try:
    project.mkdir()
    skills.mkdir(parents=True)
    fixtures = {"broken": b"BAD-UTF8 \xff\n", "zero": b"NULL-MARK\x00body", "blank": "\ufeff \n".encode(),
                "large": b"x" * 16385, "preflight": b"Unselected PINE-26\n", "label": ev.LABEL.encode()}
    for name, content in fixtures.items():
        (skills / (name + ".md")).write_bytes(content)
    message = review()
    print("Verified deduplicated 299-byte CLI review and 455-character handoff", ev.DIGEST)
    opts = profile()
    command(binary, "new", "Runbook fixture", "--folder", str(project), env=opts, cwd=root)
    transcript, = (data / "conversations").glob("*.jsonl")
    chat = transcript.stem
    app = subprocess.Popen([binary], env=opts, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    window = until("installed window", locate, 60)
    require(window.isdigit(), "Expected one desktop window")
    x("windowactivate", "--sync", window)
    until("fixture chat", lambda: visible("Chat Selection"), 55)
    phase = "previews"
    open_vault()
    invalid_previews()
    ask()
    require(len(ev.CHANGED.encode()) == label.stat().st_size, "Stale fixture must preserve byte count")
    label.write_text(ev.CHANGED)
    cli("--export-reviewed", ev.EXPORT, "runbook:label", "python-symbols", refused=True)
    phase = "stale"
    approve()
    until("stale handoff refusal", lambda: any(e["text"] == ev.REFUSAL for e in journal()))
    require(not calls and not failures and all(ev.INTRO not in e["text"] for e in journal()),
            "Stale handoff was delivered")
    print("Equal-size revision refused at approval, no CLI bytes, no dispatch and no model call")
    label.write_text(ev.LABEL)
    require(review() == message, "Restored batch differs")
    open_vault()
    ask()
    phase = "approved"
    approve()
    until("one completed local reply", lambda: len(calls) == 1 and any(
        e["sender"] == ev.MEMBER and e["kind"] == "message" for e in journal()), 175)
    phase = "settings"
    verify(calls[0])
    print("Confirmed one exact delivery and the saved local Qwen answer on the correct trigger")
    settings()
    owned()
    x("key", "alt+F4")
    require(app.wait(timeout=25) == 0, "Abnormal app exit")
    server.shutdown()
    require(len(calls) == 1 and not failures and not any(project.iterdir()), "Unexpected activity or project change")
    require({p.name: p.read_bytes() for p in skills.iterdir()} == {k + ".md": v for k, v in fixtures.items()},
            "A runbook changed")
    verify(calls[0])
    print("Verified all receipts and unchanged synthetic files after app exit. No cloud endpoint.")
except Exception:
    print("Phase", phase, "cards", len(marks), "completed replies", len(calls), "refusals", len(failures))
    if app and app.poll() is None:
        try:
            if "transcript" in globals():
                for event in journal():
                    print("journal", event["seq"], event["kind"], event["sender"], len(event["text"]),
                          len(event.get("requests", [])), "trigger", bool(event.get("trigger")))
            for part in controls():
                name = norm(part.get_name())
                match = re.search("skillvault|handover|runbook:|python-symbols|vaultqwen|chooseanai|asktosend|"
                                  "approve|conversationandexplainability|checksum|done|toolsandterminal|"
                                  "offlineskills|localrunbooks|broken|copyselectedskills", name + norm(value(part)))
                if match or part.get_role_name() in ("check box", "combo box", "alert"):
                    known = re.fullmatch(r"(runbook:(broken|zero|blank|large|label|preflight)|tool:python-symbols|"
                                         r"asktosendit|skillvault|offlineskills|handover|done|approve|include|to|chooseanai).*", name)
                    print(part.get_role_name(), name[:90] if known else (match.group(0) if match else "-"), len(name),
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
