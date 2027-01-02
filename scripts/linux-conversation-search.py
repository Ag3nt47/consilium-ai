"""Retest the installed word-search panel, including the stale Enter case from #887."""
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import time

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
        and base.parent == Path(env["RUNNER_TEMP"]).resolve() and base.name.startswith("conversation-search-")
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
(data / "council.json").write_text(json.dumps(dict(members=[], default_access="chat", default_workspace=str(project),
                                                  auto_install_updates=False, auto_update_agent_clis=False,
                                                  auto_update_switchblade=False, auto_continue=False,
                                                  auto_run_commands=False, auto_local_backup=False)))

# Create all three chats through the installed app's terminal interface before opening its native window.
fixtures = {"Birch": "Jade tulip 421", "Cobalt": "Tulip jade 817", "Sentinel": "Jade 209"}
for title, message in fixtures.items():
    command(str(binary), "new", title, cwd=base, env=options)
    command(str(binary), "say", message, "--conversation", title, cwd=base, env=options)


def journal():
    return {p.stem: [json.loads(line) for line in p.read_text().splitlines()]
            for p in (data / "conversations").glob("*.jsonl")}


def messages(log):
    return {key: [e for e in events if e["kind"] == "message"] for key, events in log.items()}


before = journal()
before_messages = messages(before)
require(len(before_messages) == 3 and all(len(es) == 1 for es in before_messages.values())
        and {e[0]["text"] for e in before_messages.values()} == set(fixtures.values())
        and all(e[0]["sender"] == "human" for e in before_messages.values()), "Fixture messages not written exactly")


def unchanged():
    after = journal()
    require(messages(after) == before_messages and set(after) == set(before), "Search changed or sent a message")
    require(all(after[k][:len(events)] == events for k, events in before.items()), "Original journal changed")


Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()
client = subprocess.Popen([str(binary)], cwd=base, env=options, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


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
        except GLib.Error:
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


def dialog():
    found = [p for p in controls() if p.get_role_name() == "dialog"
             and norm(p.get_name()) == "searcheveryconversation"]
    require(len(found) <= 1, "Ambiguous search dialog")
    return found[0] if found else None


def shown(*labels):
    d = dialog()
    if d is None:
        return False
    fields = []
    for p in walk([d]):
        fields.extend((p.get_name(), value(p)))
    combined = "".join(norm(field) for field in fields)
    return all(norm(label) in combined for label in labels)


def current(title):
    return any(p.get_role_name() == "push button"
               and norm(p.get_name()) == norm("Rename conversation: " + title) for p in controls())


def owned():
    require(x("getactivewindow") == window and x("getwindowpid", window) == str(client.pid),
            "Lost native window focus")


def key(*args):
    owned()
    x("key", "--clearmodifiers", "--delay", "0", *args)


def enter_query(query):
    owned()
    require(dialog() is None, "Search already open")
    key("ctrl+shift+f")
    d = until("search dialog", dialog)
    until("focused search input", lambda: any(
        p.get_state_set().contains(Atspi.StateType.FOCUSED)
        and p.get_role_name() in ("entry", "text", "search box", "searchbox") for p in walk([d])))
    x("type", "--clearmodifiers", "--delay", "0", query)


def opened(title):
    until("closed search and opened " + title, lambda: dialog() is None and current(title))


def select_title(title):
    enter_query(title)
    until("single title match", lambda: shown(title, "1 conversation by title"))
    key("Return")
    opened(title)


def check_two():
    until("two exact matches", lambda: shown("Birch", "Cobalt", fixtures["Birch"], fixtures["Cobalt"],
                                            "2 messages in 2 conversations"))
    require(not shown(fixtures["Sentinel"]), "One-word message was included")


def trial():
    select_title("Sentinel")
    enter_query("TuLiP JADE")
    check_two()
    # The summary gives two groups and two messages. The first row is the newer
    # conversation title; Down must select its message, not a different chat.
    key("Down", "Return")
    opened("Cobalt")
    require(any(norm(fixtures["Cobalt"]) in norm(p.get_name() or value(p)) for p in controls()),
            "Selected message missing from transcript")
    print("Mixed-case two-word query, opposite word order, one-word exclusion and keyboard navigation verified")

    def narrow_and_wait():
        enter_query("jade tulip")
        check_two()
        # Send all five key events in one X11 request sequence, with zero inter-key
        # delays. The native result is debounced for 180 ms.
        owned()
        start = time.monotonic()
        x("key", "--clearmodifiers", "--delay", "0", "space", "4", "2", "1", "Return")
        elapsed = (time.monotonic() - start) * 1000
        print("Narrow and Enter dispatch ms", round(elapsed, 2))
        require(elapsed < 160, "Input dispatch too slow to exercise the debounce regression")
        until("specific new result", lambda: shown("Birch", fixtures["Birch"], "1 message in 1 conversation"))
        require(dialog() is not None and not shown(fixtures["Cobalt"]), "Old match survived the new query")

    select_title("Sentinel")
    narrow_and_wait()
    # aria-modal excludes the underlying transcript from the accessibility tree.
    # Escape must expose the unchanged chat; then repeat and open the fresh result.
    key("Escape")
    opened("Sentinel")
    print("Immediate narrow-query plus Enter remained in search; Escape exposed the unchanged chat")
    narrow_and_wait()
    key("Down", "Return")
    opened("Birch")
    require(any(norm(fixtures["Birch"]) in norm(p.get_name() or value(p)) for p in controls()),
            "Narrowed result missing from transcript")

    enter_query("no-such-needle-941")
    until("no-match state", lambda: shown("No message or title holds that word"))
    key("Return")
    require(dialog() is not None, "Enter on an empty search closed the dialog")
    key("Escape")
    opened("Birch")
    unchanged()
    owned()
    key("alt+F4")
    require(client.wait(timeout=25) == 0, "Unexpected app exit")
    unchanged()
    print("Title and empty-result controls, three unchanged message journals, no extra sends and clean exit verified")


try:
    window = until("installed visible window", locate, 60)
    require(x("getwindowpid", window) == str(client.pid)
            and Path("/proc/%d/exe" % client.pid).resolve() == binary, "Wrong installed process")
    x("windowactivate", "--sync", window)
    until("initial transcript", lambda: any(current(title) for title in fixtures))
    trial()
except Exception:
    if client.poll() is None:
        try:
            items = list(controls())
            print("Accessible nodes", len(items), "dialog", bool(dialog()),
                  "fixture title flags", [current(title) for title in fixtures])
            for item in items:
                name = norm(item.get_name() or value(item))
                match = re.search(r"searcheveryconversation|renameconversation:|searching|conversationbytitle"
                                  r"|messages?in\d+conversations?|nomessage|birch|cobalt|sentinel|jade|tulip", name)
                if match:
                    print(item.get_role_name(), match.group(0), "label length", len(name),
                          "focused", item.get_state_set().contains(Atspi.StateType.FOCUSED))
        except GLib.Error:
            print("Accessibility tree retired")
    raise
finally:
    if client.poll() is None:
        client.terminate()
        client.wait(timeout=10)
    Atspi.exit()
