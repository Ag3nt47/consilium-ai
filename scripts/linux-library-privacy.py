"""Inspect new search traffic on two installed, disposable Linux profiles. No discovery or pairing."""
import json
import os
from pathlib import Path
import re
import secrets
import signal
import socket
import sqlite3
import subprocess
import sys
import time

QUERY = {"blue": "juniperpine", "amber": "solarpike"}
EXCERPT = {"blue": "opalblossom", "amber": "whiteorchid"}
PRIVATE = "secretarium"
COMMON = "pomegranate"
SOURCE = "Linked fixture ready"
MARKER = "Delivered fixture message"
BLOCKED = ("library_request_v1", "library_response_v1", PRIVATE, COMMON, "untickedvault",
           *QUERY.values(), *EXCERPT.values())


def check_content(raw):
    if any(word.encode() in raw.lower() for word in BLOCKED):
        raise RuntimeError("Search packet or marker found in a persistent queue or journal")


def self_test():
    check_content(json.dumps({"text": MARKER}).encode())
    for marker in BLOCKED:
        try:
            check_content(json.dumps({"payload": {"text": "prefix " + marker.upper() + " suffix"}}).encode())
        except RuntimeError:
            continue
        raise AssertionError("Missed a persisted search fixture")
    print("Detected both library controls and all query and excerpt markers. Allowed ordinary chat.")


if sys.argv[1:] == ["--self-test"]:
    self_test()
    sys.exit(0)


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
        and base.parent == Path(env["RUNNER_TEMP"]).resolve() and base.name.startswith("library-privacy-")
        and Path.home() == base / "home"
        and env.get("DISPLAY") and env.get("XAUTHORITY") and env.get("DBUS_SESSION_BUS_ADDRESS"),
        "Disposable loopback-only hosted runner required")
require(re.search(r"window id # 0x[1-9a-f]", command("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        and not re.search(r"0x[0-9a-f]+", command("xprop", "-root", "_NET_CLIENT_LIST")),
        "Expected an empty managed Xvfb display")

os.umask(0o077)
binary = Path("/usr/bin/consilium")
peer_key = secrets.token_hex(32)
apps = []
profiles = {}
Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()


def save(path, obj):
    with path.open("x") as output:
        json.dump(obj, output)


def profile(name, other):
    root = base / name
    root.mkdir()
    opts = {k: env[k] for k in ("DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "LANG", "PATH")}
    for key, folder in (("HOME", "home"), ("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "config"),
                        ("XDG_CACHE_HOME", "cache"), ("XDG_RUNTIME_DIR", "runtime"),
                        ("XDG_STATE_HOME", "state"), ("TMPDIR", "tmp"), ("CONSILIUM_DATA", "profile")):
        (root / folder).mkdir()
        opts[key] = str(root / folder)
    data, project, vault = root / "profile", root / "project", root / "vault"
    profiles[name] = data
    opts.update(GDK_BACKEND="x11", GTK_USE_PORTAL="0", WEBKIT_DISABLE_COMPOSITING_MODE="1",
                WEBKIT_DISABLE_DMABUF_RENDERER="1", CONSILIUM_SKILLS_DIR=str(data / "skills"),
                LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="1")
    project.mkdir()
    vault.mkdir()
    (project / (name + ".md")).write_text(QUERY[name] + " includes " + EXCERPT[name] + ".\n")
    (project / "common.md").write_text(COMMON + " is present in both projects.\n")
    (vault / "sealed.md").write_text(QUERY[name] + " " + PRIVATE + " untickedvault\n")
    save(data / "council.json", dict(members=[], default_workspace=str(project), default_access="chat",
         auto_install_updates=False, auto_update_agent_clis=False, auto_update_switchblade=False,
         auto_continue=False, auto_run_commands=False, auto_local_backup=False, live_replies=False))
    save(data / "features.json", {"library": True, "library_linked": True})
    save(data / "library.json", dict(shared=[str(project)], vaults=[dict(path=str(vault), for_ais=False)]))
    storage = root / "data" / "io.github.ag3nt47.consilium" / "localstorage"
    storage.mkdir(parents=True)
    db = sqlite3.connect(storage / "tauri_localhost_0.localstorage")
    db.execute("CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL ON CONFLICT FAIL)")
    prefs = dict(autoUpdate=False, autoApplyUi=False, bingWallpaper=False, effects=False)
    db.execute("INSERT INTO ItemTable VALUES(?, ?)", ("consilium.prefs", json.dumps(prefs).encode("utf-16le")))
    db.commit()
    db.close()
    command(binary, "new", name + " project", "--folder", project, cwd=root, env=opts)
    if name == "blue":
        command(binary, "say", SOURCE, cwd=root, env=opts)
    folder = data / "link"
    folder.mkdir(exist_ok=True)
    routes = [] if name == "blue" else ["127.0.0.1:8470"]
    save(folder / "link.json", dict(enabled=True, node_id="node-" + name, name=name,
         peers=[dict(node_id="node-" + other, name=other, key=peer_key, addrs=routes)]))
    return data, opts


def rows(name):
    return [json.loads(line) for p in (profiles[name] / "conversations").glob("*.jsonl")
            for line in p.read_text().splitlines()]


def outbox(name):
    return profiles[name] / "link" / "outbox.json"


def inspect():
    for data in profiles.values():
        files = [data / "link" / file for file in ("inbox.jsonl", "outbox.json", "sync_ledger.jsonl")]
        for path in (*files, *(data / "conversations").glob("*.jsonl")):
            if path.exists():
                check_content(path.read_bytes())


def final_state():
    inspect()
    for name in profiles:
        require(sum(r.get("text") == MARKER and r.get("sender") == "human" for r in rows(name)) == 1,
                "Positive control missing or repeated")
        require(not json.loads(outbox(name).read_text()), "Queue did not drain")
        require((profiles[name] / "link" / "sync_ledger.jsonl").stat().st_size > 0, "No replay ledger")


def until(label, read, seconds=30):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        require(all(app.poll() is None for app in apps), "Desktop exited before " + label)
        for _ in range(64):
            if not context.pending():
                break
            context.iteration(False)
        try:
            result = read()
            if result:
                return result
        except (GLib.Error, FileNotFoundError, json.JSONDecodeError):
            pass
        time.sleep(0.10)
    raise RuntimeError("Timed out waiting for " + label)


def launch(name, other):
    data, opts = profile(name, other)
    app = subprocess.Popen([binary], cwd=data.parent, env=opts, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    apps.append(app)

    def locate():
        try:
            w = x("search", "--all", "--onlyvisible", "--pid", str(app.pid), "--name", "^Consilium$")
            return w if w.isdigit() else None
        except subprocess.CalledProcessError:
            return None

    win = until("installed window", locate, 60)
    require(x("getwindowpid", win) == str(app.pid) and Path("/proc/%d/exe" % app.pid).resolve() == binary,
            "Wrong installed window")
    return app, win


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


def visible(*labels):
    combined = "".join(norm(f) for p in controls() for f in (p.get_name(), value(p)))
    return all(norm(label) in combined for label in labels)


def focus(app, win):
    global client, window
    client, window = app, win
    x("windowactivate", "--sync", window)
    until("active window", lambda: x("getactivewindow") == window)
    until("chat loaded", lambda: visible("Chat Selection"))


def act(label, pattern=None):
    def find():
        matches = [p for p in controls() if re.fullmatch(pattern or re.escape(norm(label)), norm(p.get_name())) and
                   p.get_state_set().contains(Atspi.StateType.ENABLED) and
                   p.get_state_set().contains(Atspi.StateType.FOCUSABLE) and p.get_action_iface()
                   and p.get_action_iface().get_n_actions()]
        require(len(matches) <= 1, "Ambiguous " + label)
        return matches[0] if matches else None

    part = until(label, find, 12)
    owned()
    require(part.get_action_iface().do_action(0), "Cannot activate " + label)
    time.sleep(0.35)


def source_journals():
    # A reconnect may have opened the newest synced chat on either desktop.
    pair = []
    for name in ("blue", "amber"):
        events = rows(name)
        matches = [r for r in events if r.get("text") == SOURCE]
        require(len(matches) == 1 and matches[0]["sender"] == "human" and matches[0]["kind"] == "message",
                "Missing or ambiguous fixture source")
        event = matches[0]
        chat = event["conversation"]
        require(re.fullmatch(r"[0-9a-f-]{36}", chat), "Invalid fixture conversation")
        meta = json.loads((profiles[name] / "conversations" / (chat + ".json")).read_text())
        require(meta["id"] == chat, "Wrong fixture metadata")
        if name == "blue":
            require(not meta.get("mirrored_at") and meta["title"] == "blue project"
                    and not event.get("via") and not event.get("source_event"), "Wrong owner conversation")
            original = event
        else:
            require(meta.get("mirrored_at") and chat != original["conversation"] and event.get("via") == "blue"
                    and event.get("source_event") == "ev:node-blue/" + original["id"], "Wrong mirror source")
        pair.append([r for r in events if r["conversation"] == chat])
    return pair


def prepare_owner():
    # Let the installed app write its startup report before freezing the journals.
    until("owner startup report", lambda: any(r["kind"] == "system" and r["sender"] == "consilium"
          and r["text"].startswith("Startup check on ") for r in rows("blue")), 85)
    focus(*peers["blue"])
    owned()
    before = source_journals()
    if not visible(SOURCE):
        act("owner Chat Selection", r"chatselection.*")
        act("original owner chat", r"blueproject(?:\.sharedchat:.*)?")
    until("original owner chat", lambda: visible(SOURCE))
    owned()
    require(source_journals() == before, "Selection changed a source journal")
    print("Verified the original owner chat and unchanged source journals before delaying delivery")


def type_text(text, *, chat=False):
    def find():
        fields = [p for p in controls() if p.get_state_set().contains(Atspi.StateType.EDITABLE) and
                  (p.get_state_set().contains(Atspi.StateType.MULTI_LINE) and value(p) == "" if chat
                   else norm(p.get_name()) == "whattolookfor")]
        require(len(fields) <= 1, "Ambiguous text input")
        return fields[0] if fields else None

    part = until("input", find, 12)
    owned()
    require(part.get_component_iface().grab_focus(), "Could not focus field")
    until("focus", lambda: part.get_state_set().contains(Atspi.StateType.FOCUSED), 5)
    if not chat:
        x("key", "ctrl+a")
    x("type", "--clearmodifiers", "--delay", "15", text)
    until("exact input", lambda: value(part) == text, 5)
    owned()


def owned():
    require(x("getactivewindow") == window and x("getwindowpid", window) == str(client.pid),
            "Wrong keyboard target")


def listen():
    with socket.socket() as connection:
        return connection.connect_ex(("127.0.0.1", 8470)) == 0


def stop(app):
    require(app in apps and app.poll() is None and Path("/proc/%d/exe" % app.pid).resolve() == binary,
            "Not a test-owned process")
    app.send_signal(signal.SIGSTOP)
    wait_io("process pause", lambda: Path("/proc/%d/stat" % app.pid).read_text().split()[2] == "T")


def wait_io(label, check):
    # Avoid accessibility calls to a stopped process. Stay inside PeerLink's 4 s idle limit.
    end = time.monotonic() + 1.4
    while time.monotonic() < end:
        if check():
            return
        time.sleep(0.02)
    raise RuntimeError("Missing " + label)


def delayed_search(sender, target):
    # A completed outbox rewrite precedes each send. Keep the recipient stopped
    # through that write, then swap roles before allowing it to answer.
    src, dst = peers[sender][0], peers[target][0]
    ledger = profiles[target] / "link" / "sync_ledger.jsonl"
    seen = ledger.stat().st_size
    before = outbox(sender).stat().st_mtime_ns
    stop(dst)
    try:
        x("key", "Return")
        wait_io("request queue write", lambda: outbox(sender).stat().st_mtime_ns > before)
        time.sleep(0.25)
        inspect()
        require(ledger.stat().st_size == seen, "Receiver committed while paused")
        before = outbox(target).stat().st_mtime_ns
        stop(src)
        dst.send_signal(signal.SIGCONT)
        wait_io("response queue write", lambda: ledger.stat().st_size > seen and
                outbox(target).stat().st_mtime_ns > before)
        time.sleep(0.25)
        inspect()
    finally:
        for app in (dst, src):
            app.send_signal(signal.SIGCONT)


def search(sender, target):
    focus(*peers[sender])
    owned()
    x("key", "ctrl+k")
    until("command palette", lambda: visible("New Conversation", "Show Token Usage"))
    x("type", "--clearmodifiers", "--delay", "18", "Search project files")
    until("library command", lambda: visible("Search project files", "Ask what a file says"))
    x("key", "Return")
    until("library panel", lambda: visible("Ask linked computers too", "Compare copies"))
    act("Ask linked computers too")
    # First establish that this is a live peer response, not an offline zero.
    type_text(PRIVATE)
    x("key", "Return")
    until("unshared vault excluded", lambda: visible(target + ": 0 found", "Nothing in this folder fits."))
    require(not visible("untickedvault"), "Private vault exposed")
    inspect()
    type_text(QUERY[target])
    time.sleep(1.7)
    delayed_search(sender, target)
    until("remote-only search result", lambda: visible(target + ": 1 found", "On " + target,
                                                       target + ".md", EXCERPT[target]))
    require(not visible("untickedvault"), "Unshared match returned")
    inspect()
    print("Remote-only result, unshared vault and delayed queue checks passed from", sender)
    type_text(COMMON)
    x("key", "Return")
    until("merged citation", lambda: visible("Same in 2 places", "common.md", target + ": 1 found"))
    inspect()
    act("Compare copies")
    act("Compare")
    until("exact shared inventory", lambda: visible("3 indexed paths across both copies",
          "Showing 2 of 2 differences", "1 is only here", "1 is only there", "blue.md", "amber.md"))
    inspect()
    print("Three indexed paths, two differences and one merged citation verified from", sender)
    owned()
    x("key", "Escape")
    until("project panel closed", lambda: not visible("Compare copies") and visible("Chat Selection"))


try:
    peers = {"blue": launch("blue", "amber")}
    until("isolated listener", listen)
    peers["amber"] = launch("amber", "blue")
    until("initial link", lambda: any(r.get("text") == SOURCE and r.get("source_event")
                                     for r in rows("amber")), 70)
    prepare_owner()
    type_text(MARKER, chat=True)
    receiver = peers["amber"][0]
    stop(receiver)
    try:
        x("key", "Return")
        wait_io("durable ordinary message", lambda: MARKER.encode() in outbox("blue").read_bytes())
        inspect()
    finally:
        receiver.send_signal(signal.SIGCONT)
    until("ordinary message", lambda: any(r.get("text") == MARKER and r.get("source_event") for r in rows("amber")))
    until("drained queues", lambda: all(not json.loads(outbox(n).read_text()) for n in peers))
    print("Ordinary control present in unacknowledged outbox and delivered to the other journal")
    search("blue", "amber")
    search("amber", "blue")
    until("final drain", lambda: all(not json.loads(outbox(n).read_text()) for n in peers))
    final_state()
    for client, window in reversed(list(peers.values())):
        x("windowactivate", "--sync", window)
        owned()
        x("key", "alt+F4")
        require(client.wait(timeout=25) == 0, "Unexpected exit")
    final_state()
    print("Both profiles exited normally with drained queues and one ordinary delivery each. No search payloads found.")
except Exception:
    # Report only control roles for known stock labels. Do not print queries, excerpts or saved state.
    if "client" in globals() and client.poll() is None:
        for p in controls():
            tag = re.search("searchprojectfiles|linkedcomputer|comparecopies|whattolookfor|nothinginthisfolder"
                            "|notconnected|notanswer|indexedpaths|samein|preparelocalindex|couldnot|found",
                            norm(p.get_name() or value(p)))
            if tag:
                print("Control", tag.group(0), p.get_role_name())
    raise
finally:
    for app in reversed(apps):
        if app.poll() is None:
            app.send_signal(signal.SIGCONT)
            app.terminate()
            app.wait(timeout=10)
    Atspi.exit()
