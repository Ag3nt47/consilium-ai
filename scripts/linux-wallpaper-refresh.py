"""Exercise wallpaper navigation and reconnect in disposable installed Linux desktops."""
from datetime import datetime, timedelta
from http.client import HTTPSConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from io import BytesIO
from threading import Thread
from PIL import Image
from hashlib import sha256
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
from gi.repository import Atspi, GLib, Gio


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def command(*args, **opts):
    return subprocess.check_output(args, text=True, timeout=15, **opts).strip()


def x(*args):
    return command("xdotool", *args)


base, trial = sys.argv[1:]
base = Path(base).resolve()
env = os.environ
require(env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
        and env.get("RUNNER_OS") == "Linux" and env.get("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai"
        and os.geteuid() != 0 and trial in ("archive", "reconnect")
        and base.parent == Path(env["RUNNER_TEMP"]).resolve() and base.name.startswith("wallpaper-")
        and Path.home() == base / "home"
        and env.get("DISPLAY") and env.get("XAUTHORITY") and env.get("DBUS_SESSION_BUS_ADDRESS"),
        "Disposable hosted runner required")
require(re.search(r"window id # 0x[1-9a-f]", command("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        and not re.search(r"0x[0-9a-f]+", command("xprop", "-root", "_NET_CLIENT_LIST")),
        "Expected an empty managed Xvfb display")

os.umask(0o077)
project = base / "workspace"
project.mkdir()
binary = "/usr/bin/consilium"
apps = []
data = base / "profile"
data.mkdir()
options = {k: env[k] for k in ("DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "LANG", "PATH", "HOME")}
for key, folder in (("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "config"), ("XDG_CACHE_HOME", "cache"),
                    ("XDG_RUNTIME_DIR", "app-runtime"), ("XDG_STATE_HOME", "state"), ("TMPDIR", "app-tmp")):
    (base / folder).mkdir()
    options[key] = str(base / folder)
options.update(CONSILIUM_DATA=str(data), GDK_BACKEND="x11", GTK_USE_PORTAL="0", WEBKIT_DISABLE_COMPOSITING_MODE="1",
               WEBKIT_DISABLE_DMABUF_RENDERER="1", CONSILIUM_SKILLS_DIR=str(data / "skills"),
               LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="1")
(data / "council.json").write_text(json.dumps(dict(members=[], default_access="chat", default_workspace=str(project),
                                                   auto_install_updates=False, auto_update_agent_clis=False,
                                                   auto_update_switchblade=False, auto_continue=False,
                                                   auto_run_commands=False, auto_local_backup=False)))

def until(label, read, seconds=35):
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
    if all(norm(item) in combined for item in labels):
        return True

    # WebKit can omit unlabelled inline text in flex boxes and contents
    # outside the modal from its accessibility tree. Copy the rendered page
    # in this private Xvfb session. Never log, save or reuse the clipboard.
    owned()
    # SettingsNav initially focuses its empty search field. Ctrl+A there
    # selects only the query. Move focus without activating or changing the day.
    previous = find("‹previous", ("push button",))
    require(len(previous) <= 1, "Ambiguous Previous button")
    if not previous:
        return False
    button = previous[0]
    if not button.get_state_set().contains(Atspi.StateType.FOCUSED):
        component = button.get_component_iface()
        require(component and component.grab_focus(), "Cannot focus Previous")
        return False  # let WebKit deliver the focus change before selecting
    owned()
    marker = "empty-selection-" + str(time.monotonic_ns())
    subprocess.run(["xsel", "--clipboard", "--input"], input=marker, text=True, check=True, timeout=3)
    try:
        x("key", "--clearmodifiers", "ctrl+a")
        time.sleep(0.08)
        owned()
        x("key", "--clearmodifiers", "ctrl+c")
        time.sleep(0.12)
        owned()
        selected = command("xsel", "--clipboard", "--output")
    finally:
        command("xsel", "--clipboard", "--clear")
    if selected == marker:
        return False
    words = norm(selected)
    checks = tuple(norm(item) in words for item in labels)
    if checks != getattr(visible, "last", None):
        print("Fresh selection: character count", len(selected), "label checks", checks)
        visible.last = checks
    return all(checks)


def owned():
    require(x("getactivewindow") == window and x("getwindowpid", window) == str(client.pid),
            "Lost focus on the disposable desktop")


def find(pattern, roles):
    return [p for p in controls() if p.get_role_name() in roles
            and re.fullmatch(pattern, norm(p.get_name() or value(p)))
            and p.get_state_set().contains(Atspi.StateType.ENABLED)]


def press(part, label):
    owned()
    action = part.get_action_iface()
    require(action and action.get_n_actions() and action.do_action(0), "Cannot activate " + label)
    print("Activated", label)
    time.sleep(0.15)


def activate(label, pattern, roles=("push button",)):
    def locate():
        matches = find(pattern, roles)
        require(len(matches) <= 1, "Ambiguous control for " + label)
        return matches[0] if matches else None
    item = until(label, locate)
    if item.get_role_name() == "check box":
        require(not item.get_state_set().contains(Atspi.StateType.CHECKED), "Expected an unchecked " + label)
    press(item, label)


cache = Path.home() / ".config" / "consilium" / "wallpapers"
cache.mkdir(parents=True)
attempts = []


class Offline(BaseHTTPRequestHandler):
    def do_CONNECT(self):
        if self.path == "www.bing.com:443":
            attempts.append(time.monotonic())
            print("Observed Bing CONNECT", len(attempts))
        self.send_error(503)

    def log_message(self, *args):
        pass


def minimized():
    return "_NET_WM_STATE_HIDDEN" in command("xprop", "-id", window, "_NET_WM_STATE")


def reconnect():
    until("cached startup", lambda: visible("Active: 20270101") and attempts)
    require(len(attempts) == 1 and not monitor.get_network_available(), "Expected one offline attempt")
    x("windowminimize", window)
    until("minimized window", minimized)
    time.sleep(2)
    (base / "reconnect").touch()
    until("GIO network available", monitor.get_network_available, 10)
    require(command("/usr/sbin/ip", "route", "show", "default").startswith("default dev wp0 "),
            "Missing isolated default route")
    time.sleep(3)
    require(minimized() and len(attempts) == 1, "Background retry or lost minimization")
    print("Network became available in the private namespace. No request while minimized.")
    restored = time.monotonic()
    x("windowactivate", "--sync", window)
    until("one immediate reconnect request", lambda: len(attempts) >= 2, 12)
    until("cached date on return", lambda: visible("Active: 20270101"))
    time.sleep(3)
    owned()
    require(not minimized() and len(attempts) == 2 and 0 <= attempts[1] - restored < 12
            and attempts[1] - attempts[0] < 50, "Expected a single early retry before the one-minute timer")
    print("One retry %.2f s after restore and %.2f s from startup attempt. Offline date retained."
          % (attempts[1] - restored, attempts[1] - attempts[0]))


def bing(path, limit):
    # Separate verification over normal HTTPS. Reject redirects and non-Bing locations.
    require(path.startswith("/") and not path.startswith("//"), "Unexpected archive URL")
    conn = HTTPSConnection("www.bing.com", timeout=12)
    try:
        conn.request("GET", path, headers={"User-Agent": "ConsiliumDesktopApp/1.0"})
        reply = conn.getresponse()
        require(reply.status == 200, "Bing HTTP %d" % reply.status)
        body = reply.read(limit + 1)
        require(0 < len(body) <= limit, "Unexpected response length")
        return body
    finally:
        conn.close()


def reference(index):
    meta = json.loads(bing("/HPImageArchive.aspx?format=js&idx=%d&n=1&mkt=en-US" % index, 1 << 20))
    image, = meta["images"]
    date = image["startdate"]
    require(re.fullmatch(r"\d{8}", date) and image["title"].strip() and image["copyright"].strip(),
            "Incomplete archive metadata")
    url = image["url"].removeprefix("https://www.bing.com")
    require(url.startswith("/th?"), "Unexpected image path")
    jpeg = bing(url, 16 << 20)
    with Image.open(BytesIO(jpeg)) as photo:
        require(photo.format == "JPEG" and min(photo.size) >= 480, "Expected a wallpaper JPEG")
        photo.verify()
    image["digest"] = sha256(jpeg).hexdigest()
    print("Independent archive", index, date, len(jpeg), image["digest"])
    return image


def verify_files(*images):
    expected = {"bing_%s.jpg" % i["startdate"]: i["digest"] for i in images}
    require({p.name for p in cache.iterdir()} == set(expected), "Unexpected cache contents")
    for name, digest in expected.items():
        path = cache / name
        require(path.is_file() and not path.is_symlink() and sha256(path.read_bytes()).hexdigest() == digest,
                "Wrong cache image bytes")


def archive():
    today, yesterday = references
    until("fresh image", lambda: (cache / ("bing_%s.jpg" % today["startdate"])).exists())
    verify_files(today)
    print("Startup JPEG matched independent archive hash")
    until("active archive title", lambda: visible("Active: " + today["title"], "Today"))
    print("Fresh startup image and title matched the public archive")
    for image, button, label in ((yesterday, "‹previous", "Yesterday · 2 of 8"),
                                 (today, "next›", "Today · 1 of 8")):
        activate(button, button)
        date = datetime.strptime(image["startdate"], "%Y%m%d")
        formatted = f"{date:%b} {date.day}, {date.year}"
        until("preview title, date, attribution and active day",
              lambda: visible("Active: " + image["title"], label, formatted + " · " + image["copyright"]), 18)
        verify_files(today, yesterday)
        print("Matched preview title, date, attribution, index and both cache hashes", image["startdate"])


Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()
proxy = None
try:
    if trial == "reconnect":
        require({name for _, name in socket.if_nameindex()} == {"lo", "wp0", "wp1"}
                and not command("/usr/sbin/ip", "route", "show", "default"), "Expected isolated network")
        monitor = Gio.NetworkMonitor.get_default()
        require(not monitor.get_network_available(), "Expected disconnected desktop")
        proxy = ThreadingHTTPServer(("127.0.0.1", 0), Offline)
        Thread(target=proxy.serve_forever, daemon=True).start()
        options["HTTPS_PROXY"] = "http://127.0.0.1:%d" % proxy.server_port
        Image.new("RGB", (32, 24), (15, 211, 82)).save(cache / "bing_20270101.jpg")
        baseline = (cache / "bing_20270101.jpg").read_bytes()
    else:
        references = [reference(0), reference(1)]
        dates = [datetime.strptime(i["startdate"], "%Y%m%d") for i in references]
        require(dates[0] - dates[1] == timedelta(days=1)
                and references[0]["digest"] != references[1]["digest"]
                and references[0]["title"] != references[1]["title"], "Expected distinct consecutive days")
        verify_files()
    command(binary, "new", "Wallpaper", cwd=base, env=options)
    client, window = launch(data, options)
    x("windowactivate", "--sync", window)
    activate("Settings", "settings")
    if trial == "reconnect":
        reconnect()
    else:
        archive()
    owned()
    x("key", "alt+F4")
    require(client.wait(timeout=25) == 0, "Unexpected app exit")
    if trial == "archive":
        verify_files(*references)
    else:
        require((cache / "bing_20270101.jpg").read_bytes() == baseline and len(attempts) == 2,
                "Fallback changed or extra request")
    print("Clean exit and cache recheck passed")
except Exception:
    print("Cache entries", len(list(cache.iterdir())), "offline attempts", len(attempts))
    if "client" in globals() and client.poll() is None:
        try:
            for item in controls():
                name = norm(item.get_name() or value(item))
                match = re.search(r"settings|previous|next|wallpaper|failed|active:|yesterday|today|of8", name)
                if match:
                    print(item.get_role_name(), match.group(0), "length", len(name),
                          "enabled", item.get_state_set().contains(Atspi.StateType.ENABLED))
        except GLib.Error:
            print("Accessibility tree retired")
    raise
finally:
    for app in reversed(apps):
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)
    if proxy:
        proxy.shutdown()
        proxy.server_close()
    Atspi.exit()
