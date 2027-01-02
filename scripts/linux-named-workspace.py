"""Operate the named Workspace control in a verified installed Linux desktop."""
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
        and base.parent == Path(env["RUNNER_TEMP"]).resolve() and base.name.startswith("named-workspace-")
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

# Seed a single private chat using the installed terminal interface.
fixtures = {"Workspace fixture": "Workspace control sentinel 421"}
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
require(len(before_messages) == 1 and all(len(es) == 1 for es in before_messages.values())
        and {e[0]["text"] for e in before_messages.values()} == set(fixtures.values())
        and all(e[0]["sender"] == "human" for e in before_messages.values()), "Fixture messages not written exactly")


def unchanged():
    after = journal()
    require(messages(after) == before_messages and set(after) == set(before), "Workspace action changed or sent a message")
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



def current():
    return any(p.get_role_name() == "push button"
               and norm(p.get_name()) == norm("Rename conversation: Workspace fixture") for p in controls())


def owned():
    require(x("getactivewindow") == window and x("getwindowpid", window) == str(client.pid),
            "Lost native window focus")


def showing(part):
    return part.get_state_set().contains(Atspi.StateType.SHOWING)


def toggle():
    found = [p for p in controls() if p.get_role_name() in ("push button", "toggle button")
             and norm(p.get_name()) == "workspace" and showing(p)]
    require(len(found) <= 1, "Ambiguous visible named Workspace button")
    return found[0] if found else None


def workspace_visible():
    return any(norm(p.get_name()) == "projectworkspace" and showing(p)
               and p.get_role_name() not in ("push button", "toggle button") for p in controls())


def geometry():
    return {k: int(v) for k, v in re.findall(r"^(X|Y|WIDTH|HEIGHT)=(-?\d+)$",
             x("getwindowgeometry", "--shell", window), re.M)}


def click_toggle():
    owned()
    part = until("unique visible named Workspace button", toggle)
    rect = part.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
    g = geometry()
    require(rect.width > 0 and rect.height > 0 and rect.x >= g["X"] - 10 and rect.y >= g["Y"] - 10
            and rect.x + rect.width <= g["X"] + g["WIDTH"] + 10
            and rect.y + rect.height <= g["Y"] + g["HEIGHT"] + 10,
            "Workspace control lies outside the owned window")
    x("mousemove", str(rect.x + rect.width // 2), str(rect.y + rect.height // 2), "click", "1")


def trial():
    # Test three actual client widths, not CSS viewport emulation. The app's min width is 760.
    for width in (1240, 1000, 800):
        owned()
        x("windowsize", "--sync", window, str(width), "820")
        until("exact client size", lambda: geometry().get("WIDTH") == width)
        until("visible named action and hidden panel", lambda: toggle() is not None and not workspace_visible())
        click_toggle()
        until("opened Project Workspace", workspace_visible)
        require(current(), "Workspace opened a different conversation")
        click_toggle()
        until("closed Project Workspace and retained named action", lambda: toggle() is not None and not workspace_visible())
        require(current(), "Workspace closed into a different conversation")
        unchanged()
        print("Native window width", width, "named Workspace opened and closed its Project Workspace; journal unchanged")
    owned()
    x("key", "--clearmodifiers", "alt+F4")
    require(client.wait(timeout=25) == 0, "Unexpected app exit")
    unchanged()
    print("Three native widths, original conversation and message unchanged, zero extra sends, clean exit")


try:
    window = until("installed visible window", locate, 60)
    require(x("getwindowpid", window) == str(client.pid)
            and Path("/proc/%d/exe" % client.pid).resolve() == binary, "Wrong installed process")
    x("windowactivate", "--sync", window)
    until("initial transcript", current)
    trial()
except Exception:
    if client.poll() is None:
        try:
            print("Native window geometry", geometry() if "window" in globals() else None,
                  "named action", bool(toggle()), "workspace section", workspace_visible())
        except GLib.Error:
            print("Accessibility tree retired")
    raise
finally:
    if client.poll() is None:
        client.terminate()
        client.wait(timeout=10)
    Atspi.exit()
