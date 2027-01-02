"""Installed Linux proposal acceptance on a disposable, loopback-only hosted runner."""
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

import proposal_evidence as ev
from proposal_evidence import require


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
        and root.parent == Path(env["RUNNER_TEMP"]).resolve() and root.name.startswith("proposal-")
        and Path.home() == root / "home" and env.get("DISPLAY") and env.get("XAUTHORITY")
        and env.get("DBUS_SESSION_BUS_ADDRESS"), "Disposable loopback-only hosted runner required")
require(re.search(r"window id # 0x[1-9a-f]", command("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        and not re.search(r"0x[0-9a-f]+", command("xprop", "-root", "_NET_CLIENT_LIST")),
        "Expected an empty managed Xvfb display")
os.umask(0o077)
binary = "/usr/bin/consilium"
driver = Path(__file__).with_name("proposal-model.mjs").resolve()
project = root / "project"
data = root / "profile"
questions = data / "feature-asks"
records = data / "update-proposals.json"
source = "Palette acceptance fixture"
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
            require(self.path == "/v1/chat/completions" and 0 < size < 65536 and len(calls) < 3,
                    "Unexpected provider request")
            body = json.loads(self.rfile.read(size))
            who, mode = [("lark", "plan"), ("lark", "edit"), ("wren", "review")][len(calls)]
            require(self.headers.get("Authorization") == "Bearer fixture-" + who and body["model"] == who
                    and not body.get("tools") and not body.get("stream"), "Unexpected Council role")
            # A model call must be downstream of the real local approval. The
            # request cannot contain our conversation, markers or other context.
            require(len(decisions) == 2 and decisions[-1][2] == "Approved", "Unapproved model call")
            verify_decisions()
            ev.verify_project(project, base)
            system, prompt = (message["content"] for message in body["messages"])
            require(ev.TITLE in prompt and ev.FAIL in prompt and ev.CHECK in prompt
                    and source not in prompt and "[HUMAN_ONLY]" not in prompt, "Unexpected evidence")
            if mode == "plan":
                require("You propose one small update" in system and "FILES:" in prompt
                        and "Record palette constraint" in prompt, "Missing proposal instructions")
            elif mode == "edit":
                require("@@FIND" in system and "===== palette.txt =====\n" + ev.ORIGINAL in prompt
                        and calls[0][2][len(ev.PLAN):] in prompt, "Missing plan or source")
            else:
                shade = calls[1][2].splitlines()[-2]
                require("second pair of eyes" in system and ev.CHECK + " passed" in prompt
                        and "diff --git a/palette.txt b/palette.txt" in prompt
                        and "-shade=jade\n+" + shade + "\n count=7" in prompt, "Missing checked diff")
            result = subprocess.run([node, driver, mode], input=json.dumps(body["messages"]), text=True, cwd=root,
                                    timeout=90, check=True, stdout=subprocess.PIPE)
            generated = json.loads(result.stdout.strip().splitlines()[-1])
            answer, usage = generated["response"], generated["usage"]
            require(usage["prompt_tokens"] > 0 and usage["completion_tokens"] > 0 and
                    usage["total_tokens"] == usage["prompt_tokens"] + usage["completion_tokens"], "Invalid usage")
            if mode == "edit":
                require(re.fullmatch(re.escape(ev.EDIT) + "(blue|cyan|navy)\n@@END", answer),
                        "Unexpected edit target or bytes")
            calls.append((who, mode, answer, usage["total_tokens"]))
            print("Qwen CPU", who, mode, usage, "reply SHA256", sha256(answer.encode()).hexdigest())
            self.send_json({"model": who, "choices": [{"index": 0, "finish_reason": "stop",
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
    save("features.json", {"update_proposals": True})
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
            if pattern == "reviewdiff" and scope == "proposedupdates" and role == "combo box":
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
    x("type", "--delay", "25", "Proposed updates")
    activate("proposal panel", "proposedupdates(?:turnsonefailingcheck.*)?")


def start():
    open_panel()
    activate("New proposal", "newproposal", tab=True)
    until("project task, reviewer and check", lambda: visible(ev.TITLE, "Wren Reviewer reviews it", ev.CHECK))
    activate("Ask to start", "asktostart")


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


def proposal(state):
    one, = read(records)
    require(one["state"] not in ("failed", "stopped"), "Proposal stopped before " + state)
    return one if one["state"] == state else None


def check_merge():
    require(proposal("merged") == dict(ready, state="merged") and not failures, "Proposal changed on merge")
    verify_decisions()
    ev.verify_project(project, base, ready, shade, merged=True)
    ev.verify_proposal(proposal("merged"), chat, project, base, calls, "merged")
    require(not list((data / "night").glob("update-*")), "Disposable proposal copy was retained")


server = HTTPServer(("127.0.0.1", 0), Provider)
Thread(target=server.serve_forever, daemon=True).start()
Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()
try:
    base = ev.make_project(project)
    opts = profile()
    command(binary, "new", "Palette trial", "--folder", str(project), env=opts, cwd=root)
    command(binary, "say", source, env=opts, cwd=root)
    transcript, = (data / "conversations").glob("*.jsonl")
    chat = transcript.stem
    require(read(transcript.with_suffix(".json"))["workspace"] == str(project), "Missing fixture project")
    app = subprocess.Popen([binary], env=opts, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    window = until("installed window", locate, 60)
    require(window.isdigit(), "Expected one desktop window")
    x("windowactivate", "--sync", window)
    until("fixture chat", lambda: visible(source, "Chat Selection"), 60)
    print("Started installed proposal trial with failing project check", base)
    action = ev.run_action(project, base)
    start()
    decide(action, False)
    time.sleep(2)
    require(not calls and not records.exists() and not list((data / "night").glob("update-*")),
            "Denial started proposal work")
    ev.verify_project(project, base)
    print("Denial left no proposal, copy, provider request or branch")
    start()
    decide(action, True)
    ready = until("reviewed proposal", lambda: proposal("ready"), 240)
    shade = ev.verify_proposal(ready, chat, project, base, calls)
    ev.verify_project(project, base, ready, shade)
    print("Recorded failing baseline and passing check, explicit review, one commit and unchanged main",
          ready["commit"], "shade", shade)
    open_panel()
    until("unmerged status", lambda: visible("Passed, waiting for you", "It is on its own branch."))
    activate("Review diff", "reviewdiff", "proposedupdates")
    activate("Unified diff", "unifieddiff")
    until("exact diff and commit", lambda: visible(ready["commit"], "-shade=jade", "+shade=" + shade, "count=7"))
    ev.verify_project(project, base, ready, shade)
    activate("request reviewed merge", "asktomergeit", "reviewdiff")
    decide(ev.merge_action(project, base, ready), True)
    until("merged proposal", lambda: proposal("merged"))
    check_merge()
    open_panel()
    until("local merge, unshared and unreleased status", lambda: visible("It is in the branch you have open.",
          "This project has no copy on GitHub", "Nothing is known yet.", "No release this computer knows of has it."))
    activate("close panel", "done", "proposedupdates")
    owned()
    x("key", "alt+F4")
    require(app.wait(timeout=25) == 0, "Unexpected app exit")
    check_merge()
    print("Verified separate run and merge approvals, exact merge parents, unchanged checks and clean main",
          ev.git(project, "rev-parse", "HEAD"), "after exit. No remote, tag or release.")
except Exception:
    if app and app.poll() is None:
        try:
            print("Provider calls", len(calls), "cards", len(decisions))
            if records.exists():
                for record in read(records):
                    print("State", record["state"], "tries", len(record["tried"]),
                          "before failure", ev.FAIL in record["before"], "after pass", ev.CHECK + " passed" in record["after"])
            for part in controls():
                label = norm(part.get_name())
                match = re.search("palette|proposedupdates|newproposal|asktostart|approve|deny|reviewdiff|unifieddiff|"
                                  "controlroom|writtenby|wrenreviewer|nowriter|nosecondai|asktomerge|passed,waiting|"
                                  "conversationandexplainability|propos[eal]|merged|done|chatselection|different",
                                  label + norm(value(part)))
                if match:
                    print(part.get_role_name(), match.group(0), len(label),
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
