"""Installed Linux discussion and vote checks on a disposable, loopback-only hosted runner."""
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

import consensus_evidence as vote
import discussion_evidence as ev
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
calls, failures, abandoned = [], [], []
app = None
phase = "setup"
consensus = env["TRIAL"] == "consensus"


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
        self.send_json({"data": [{"id": who} for who in ev.MEMBERS]})

    def do_POST(self):
        try:
            size = int(self.headers.get("Content-Length", "0"))
            require(self.path == "/v1/chat/completions" and 0 < size < 500000,
                    "Unexpected model request")
            body = json.loads(self.rfile.read(size))
            who = body["model"]
            require(who in ev.MEMBERS and self.headers.get("Authorization") == "Bearer fixture-" + who
                    and not body.get("tools") and not body.get("stream"), "Unexpected Council transport")
            prompt = "\n".join(m["content"] for m in body["messages"])
            resume = ev.RESUME in prompt
            model_task = "ballot"
            if consensus:
                require(phase in ("proposals", "votes") and not resume, "Unrequested vote")
                vote.check_request(who, prompt, calls, phase == "votes")
                turn = 1 if phase == "proposals" else 2
                model_task = "proposal" if turn == 1 else "vote"
            elif resume:
                require(phase == "resume" and not any(row[0] == who for row in fresh), "Unexpected fresh ballot")
                turn = 1
            else:
                require(phase == "discussion" and ev.ASK in prompt and len(calls) < 2 * ev.ROUNDS,
                        "Unrequested ballot or discussion limit exceeded")
                turn = 1 + sum(c[0] == who for c in calls)
                require(f"This is round {turn} of {ev.ROUNDS} of a discussion" in prompt, "Wrong discussion round")
            saw_peer = turn == 2 if consensus else any(
                other != who and answer in prompt for other, _, answer, _, _ in calls)
            print("Received", who, "round", turn, "prompt characters", len(prompt), "peer context", saw_peer)
            # The other participant can still have a pending HTTP request as the
            # Council stops. Never inject an error to make the discussion end.
            result = subprocess.run([node, driver, model_task, str(len(calls) + len(fresh) + 1)],
                                    input=json.dumps(body["messages"]), cwd=root, timeout=115,
                                    text=True, check=True, stdout=subprocess.PIPE)
            generated = json.loads(result.stdout.strip().splitlines()[-1])
            answer, usage = generated["response"], generated["usage"]
            require(usage["prompt_tokens"] > 0 and usage["completion_tokens"] > 0 and
                    usage["total_tokens"] == usage["prompt_tokens"] + usage["completion_tokens"], "Invalid usage")
            if consensus:
                choice = (ev.validate_ballot if turn == 1 else vote.vote)(answer)
                calls.append((who, answer, usage["total_tokens"]))
                print("Qwen CPU", who, model_task, choice, usage, "reply SHA256", sha256(answer.encode()).hexdigest())
                return self.send_json({"model": who, "choices": [{"index": 0, "finish_reason": "stop",
                                       "message": {"role": "assistant", "content": answer}}], "usage": usage})
            color = ev.validate_ballot(answer)
            receipt = who, turn, answer, usage["total_tokens"], saw_peer
            pending = not resume and held.exists() and chat in read(held)
            (fresh if resume else abandoned if pending else calls).append(receipt)
            print("Qwen CPU", who, "round", turn, color, usage, "cancelled in flight", pending,
                  "reply SHA256", sha256(answer.encode()).hexdigest())
            try:
                self.send_json({"model": who, "choices": [{"index": 0, "finish_reason": "stop",
                                "message": {"role": "assistant", "content": answer}}], "usage": usage})
            except (BrokenPipeError, ConnectionResetError):
                require(pending, "Unexpected client disconnect")
        except Exception as error:
            failures.append(True)
            print("Provider rejected a request", type(error).__name__,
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
                              guides_on_demand=True, live_replies=False, super_harness=False))
    save("features.json", {"swarm_presets": True} if consensus else {"chat_breaker": True})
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


def activate(pattern, scope=None, count=1):
    def find():
        matches = [p for p in controls() if "button" in p.get_role_name()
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


def ask(text, *flags):
    result = subprocess.run([binary, "ask", text, "-c", chat, *flags], cwd=root, env=opts,
                            text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=570)
    # The provider processes requests serially. Wait behind any already
    # dispatched HTTP requests before reading evidence or releasing the hold.
    probe = HTTPConnection("127.0.0.1", server.server_port, timeout=240)
    try:
        probe.request("GET", "/v1/models")
        response = probe.getresponse()
        require(response.status == 200 and response.read(), "Provider did not drain")
    finally:
        probe.close()
    if result.returncode:
        print("Installed ask returned", result.returncode, "during", phase)
    require(result.returncode == 0 and not failures, "Discussion did not end normally")


def check(draft, history):
    ev.check_project(project, base, staged_tree, draft)
    ev.check_points(project, base, chat, read(records), history)
    require(not failures and read(records)["tripped"] == trip and chat in read(held)
            and not fresh and len(abandoned) <= len(ev.MEMBERS), "Unexpected activity during hold")


def run_vote():
    global app, window, phase
    rounds = data / "council-rounds.json"
    # Only the preset is seeded. The installed CLI must create the round
    # and the installed desktop watcher must finish it from the saved state.
    with rounds.open("x") as output:
        json.dump({"presets": {chat: "consensus"}}, output)
    phase = "proposals"
    ask(vote.ASK)
    first = vote.verify(chat, journal(), read(rounds), calls)
    print("Installed CLI saved two answers and a pending vote.", first[0])
    phase = "votes"
    app = subprocess.Popen([binary], env=opts, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    window = until("installed window", locate, 60)
    require(window.isdigit(), "Expected one desktop window")
    x("windowactivate", "--sync", window)
    until("exactly one completed vote", lambda: read(rounds)["over"] and any(
        e["text"].startswith(("Consensus:", "No consensus:")) for e in journal()), 320)
    ballots, summary = vote.verify(chat, journal(), read(rounds), calls, first)
    phase = "finished"
    print("Original answers, vote, totals and majority agree.", ballots, summary, "tokens", sum(c[2] for c in calls))
    until("chat with the final tally", lambda: visible(summary, "Chat Selection"), 45)
    owned()
    x("key", "ctrl+k")
    until("command palette", lambda: visible("New Conversation", "Control Room"))
    owned()
    x("type", "--delay", "25", "Ways to share the work")
    activate("waystosharethework.*")
    until("finished consensus panel", lambda: visible("Finished in this conversation", "Vote on the answer", summary))
    activate("done", "ideasandwaystosharethework")
    # Keep the desktop open beyond a full watcher interval to catch duplicate calls.
    time.sleep(3)
    owned()
    x("key", "alt+F4")
    require(app.wait(timeout=25) == 0 and not failures, "Unexpected exit or extra call")
    require(vote.verify(chat, journal(), read(rounds), calls, first) == (ballots, summary), "Result changed at exit")
    ev.check_project(project, base, staged_tree, ev.DRAFT)
    print("Installed vote verified through desktop exit. Four calls, two roles, one local model, no third turn.")


server = HTTPServer(("127.0.0.1", 0), Provider)
Thread(target=server.serve_forever, daemon=True).start()
Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()
fresh = []
records = None
try:
    base, staged_tree = ev.make_project(project)
    opts = profile()
    command(binary, "new", "Activity summary", "--folder", str(project), env=opts, cwd=root)
    folder = data / "conversations"
    meta, = [p for p in folder.glob("*.json") if re.fullmatch("[0-9a-f-]{36}", p.stem)]
    chat = meta.stem
    require(read(meta)["workspace"] == str(project), "Wrong fixture project")
    transcript = meta.with_suffix(".jsonl")
    held = folder / "held.json"
    records = data / "chat-breaker" / (chat + ".json")
    require(not records.exists() and (not held.exists() or not read(held)), "Unexpected initial stop state")
    if consensus:
        run_vote()
        raise SystemExit(0)
    phase = "discussion"
    print("Starting real local discussion, at most", ev.ROUNDS, "answers each")
    ask(ev.ASK, "--discuss", str(ev.ROUNDS))
    previous = journal()
    watched = read(records)
    stopped = ev.verify(chat, previous, watched, read(held), calls)
    trip = watched["tripped"]
    print("Stopped", len(calls), "posted answers,", sum(c[3] for c in calls), "tokens", trip["why"])
    phase = "held"
    check(ev.DRAFT, [ev.DRAFT])

    # Only the fixture operator edits the disposable draft. Both participants
    # have chat access and their ballots contain no tools or commands.
    (project / "draft.txt").write_text(ev.EDIT + "\n")
    check(ev.EDIT, [ev.DRAFT])
    app = subprocess.Popen([binary], env=opts, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    window = until("installed window", locate, 60)
    require(window.isdigit(), "Expected one desktop window")
    x("windowactivate", "--sync", window)
    until("saved stop reason", lambda: visible(trip["why"], "Chat Selection"), 60)
    owned()
    x("key", "ctrl+k")
    until("command palette", lambda: visible("New Conversation", "Control Room"))
    owned()
    x("type", "--delay", "25", "Loop breaker")
    activate("loopbreaker.*")
    until("stopped panel", lambda: visible("Last stop here", trip["why"], "States of the project files",
                                          "Your branch and staged changes stay as they are"))
    check(ev.EDIT, [ev.DRAFT])
    activate("gobacktothefilesof.*", "loopbreaker")
    until("original draft", lambda: visible("Put back 1 file", "Before you went back", "draft.txt"))
    check(ev.DRAFT, [ev.DRAFT, ev.EDIT])
    print("Restored the snapshot while preserving HEAD, branch and staged caption.")
    # The panel's default order is newest first. Exactly two saved states
    # should now be available, most recently the operator's manual draft.
    activate("gobacktothefilesof.*", "loopbreaker", count=2)
    until("reinstated manual change", lambda: len(read(records)["states"]) == 3
          and visible("Put back 1 file", "2 times", "Before you went back"))
    check(ev.EDIT, [ev.DRAFT, ev.EDIT, ev.DRAFT])
    activate("done", "loopbreaker")
    owned()
    x("key", "alt+F4")
    require(app.wait(timeout=25) == 0, "Unexpected desktop exit")
    check(ev.EDIT, [ev.DRAFT, ev.EDIT, ev.DRAFT])
    print("Undid the rollback. Hold survived desktop restart and exit.")
    # A read-only parser probe separates --to name lookup from the
    # restart test. Never retry a potentially dispatched message.
    lookup = subprocess.run([binary, "log", "-c", chat, "-n", "1", "--to", stopped], cwd=root, env=opts,
                            text=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=15)
    if lookup.returncode:
        require(lookup.returncode == 2 and "no AI called " + stopped in lookup.stderr,
                "Unexpected error on the read-only CLI name probe")
        print("Separate CLI limitation: --to cannot resolve a custom participant at parse time.")
    else:
        print("Custom CLI name resolved.")
    check(ev.EDIT, [ev.DRAFT, ev.EDIT, ev.DRAFT])
    phase = "resume"
    ask(ev.RESUME)
    ev.verified_restart(chat, journal(), previous, read(records), read(held), fresh, trip)
    ev.check_project(project, base, staged_tree, ev.EDIT)
    ev.check_points(project, base, chat, read(records), [ev.DRAFT, ev.EDIT, ev.DRAFT, ev.EDIT])
    require(not failures and len(abandoned) <= len(ev.MEMBERS), "Unexpected provider activity")
    print("Fresh human message released the hold and reset the counter. New answers", len(fresh),
          "cancelled in flight", len(abandoned), "two roles on one local Qwen model.")
except Exception:
    print("Stage", phase, "calls", len(calls), "cancelled", len(abandoned), "rejected", len(failures))
    if not consensus and records and records.is_file():
        state = read(records)
        print("Snapshots", [s["by"] for s in state["states"]], "trip", bool(state["tripped"]))
    if records and transcript.is_file():
        print("Journal", [(r["seq"], r["kind"], r["sender"]) for r in journal()])
    if app and app.poll() is None:
        try:
            for part in controls():
                match = re.search("waystosharethework|ideasandways|finishedin|consensus|voteon|loopbreaker|goback|laststop|beforeyou|putback|times|state|draft.txt|done|"
                                  "chatselection|controlroom|gavethesameanswer|activitysummary|afteriris|afterwren",
                                  norm(part.get_name()) + norm(value(part)))
                if match:
                    print(part.get_role_name(), match.group(0), "enabled",
                          part.get_state_set().contains(Atspi.StateType.ENABLED))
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
