"""Exercise the installed WebKitGTK source panel on the hosted Xvfb display only."""
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import subprocess
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def command(*args):
    return subprocess.check_output(args, timeout=6, text=True).strip()


def x(*args):
    return command("xdotool", *args)


root = Path(sys.argv[1]).resolve()
env = os.environ
require(env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
        and env.get("RUNNER_OS") == "Linux" and env.get("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai"
        and env.get("DISPLAY") and env.get("XAUTHORITY") and env.get("DBUS_SESSION_BUS_ADDRESS")
        and root.parent == Path(env["RUNNER_TEMP"]).resolve() and root.name.startswith("outline-")
        and Path.home() == root / "home" and Path(env["XDG_DATA_HOME"]) == root / "data",
        "Use the disposable hosted Linux outline job")
require(re.search(r"window id # 0x[1-9a-f]", command("xprop", "-root", "_NET_SUPPORTING_WM_CHECK")),
        "Window manager missing")
require(not re.search(r"0x[0-9a-f]+", command("xprop", "-root", "_NET_CLIENT_LIST")),
        "Expected an empty display")
profile = root / "profile"
downloads = root / "home" / "Downloads"
source = root / "project" / "widget.ts"
download = downloads / "edited-widget.ts.txt"
require(not any(profile.iterdir()) and not any(downloads.iterdir()) and not any(source.parent.iterdir()),
        "Expected a fresh profile, project and download folder")
original = b'export class Widget {\n  draw() { return "jade"; }\n  clear() { return 0; }\n}\nexport const color = "caf\xc3\xa9";\n'
edited = original.replace(b"jade", b"onyx")
changed = original.replace(b"return 0", b"return 7")
require(sha(original) == "bbe1014b21647ceff8c8641c3e2206fdbd7609877a9dbb468346762d14ad8e0e"
        and sha(edited) == "41b0a4b49909224aea28784be2c8194d95b1d252155300e67950b442286aa284"
        and len(original) == len(changed) == 106 and changed != original, "Invalid fixture")
outline = '"widget.ts" — 4 rows\n1-4 class Widget\n2 member Widget.draw\n3 member Widget.clear\n5 binding color'
filtered = '"widget.ts" — 1 rows\n2 member Widget.draw'
refusal = "The selected file changed or became unreadable. Select the file again and rebuild its outline."
source.write_bytes(original)
settings = profile / "council.json"
settings.write_text(json.dumps(dict(members=[], auto_install_updates=False, auto_update_agent_clis=False,
                                    auto_continue=False, auto_run_commands=False, auto_local_backup=False)))
storage = root / "data" / "io.github.ag3nt47.consilium" / "localstorage"
storage.mkdir(parents=True)
db = sqlite3.connect(storage / "tauri_localhost_0.localstorage")
db.execute("CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL ON CONFLICT FAIL)")
prefs = dict(autoUpdate=False, autoApplyUi=False, bingWallpaper=False, effects=False)
db.execute("INSERT INTO ItemTable VALUES(?, ?)", ("consilium.prefs", json.dumps(prefs).encode("utf-16le")))
db.commit()
db.close()
app_env = {k: env[k] for k in ("HOME", "DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "TMPDIR",
                               "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR", "XDG_STATE_HOME", "XDG_DATA_HOME")}
app_env.update(PATH="/usr/bin:/bin", LANG="C.UTF-8", GDK_BACKEND="x11", GTK_USE_PORTAL="0",
               CONSILIUM_DATA=str(profile), CONSILIUM_SKILLS_DIR=str(profile / "skills"),
               WEBKIT_DISABLE_DMABUF_RENDERER="1", WEBKIT_DISABLE_COMPOSITING_MODE="1",
               LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="1", http_proxy="http://127.0.0.1:1",
               https_proxy="http://127.0.0.1:1")
binary = "/usr/bin/consilium"
subprocess.run([binary, "new", "Offline outline fixture", "--folder", str(source.parent)],
               cwd=root, env=app_env, check=True, timeout=20)
Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()


def wait(label, check, seconds=18):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        require(app.poll() is None, "Consilium exited before " + label)
        for _ in range(80):
            if not context.pending():
                break
            context.iteration(False)
        try:
            result = check()
            if result:
                return result
        except GLib.Error:
            # The web process can retire an accessible as React replaces a subtree.
            pass
        time.sleep(0.16)
    raise RuntimeError("Timed out waiting for " + label)


def main_window():
    try:
        window = x("search", "--all", "--onlyvisible", "--pid", str(app.pid), "--limit", "1", "--name", "^Consilium$")
        if window and x("getactivewindow") == window and x("getwindowpid", window) == str(app.pid):
            return window
    except subprocess.CalledProcessError:
        pass
    return None


def owned(window):
    require(x("getactivewindow") == window and x("getwindowpid", window) == str(app.pid),
            "Expected an active window of the installed Consilium process")


def children(node):
    for index in range(node.get_child_count()):
        child = node.get_child_at_index(index)
        if child:
            yield child


def nodes():
    # Only walk the accessible application that owns our verified top-level window.
    stack = [a for a in children(desktop) if a.get_process_id() == app.pid]
    for _ in range(4500):
        if not stack:
            return
        node = stack.pop()
        yield node
        stack.extend(reversed(list(children(node))))
    raise RuntimeError("Unexpectedly large accessible tree")


def value(node):
    reader = node.get_text_iface()
    return Atspi.Text.get_text(reader, 0, -1) if reader else ""


def matching(label, node):
    name = (node.get_name() or "").strip()
    # WebKitGTK exposes the sidebar button with its CSS text-transform applied.
    # Keep the complete accessible name and compare exported data byte-for-byte.
    if name.casefold() == label.casefold():
        return True
    if label == "Source file" and name in ("Choose File", "Choose File…", "Browse…"):
        return True
    return not name and node.get_role_name() in ("paragraph", "static", "text", "label", "alert",
                                                "push button", "toggle button") and value(node).casefold() == label.casefold()


def control(label, editor=False):
    for node in nodes():
        if not matching(label, node):
            continue
        state = node.get_state_set()
        if editor:
            if state.contains(Atspi.StateType.EDITABLE):
                return node
        elif state.contains(Atspi.StateType.ENABLED) and (
                state.contains(Atspi.StateType.FOCUSABLE) or "button" in node.get_role_name()):
            return node
    return None


def focus(node):
    owned(main)
    require(node.get_component_iface().grab_focus(), "Control rejected keyboard focus")
    wait("focus on the requested control", lambda: node.get_state_set().contains(Atspi.StateType.FOCUSED), 5)
    owned(main)


def activate(label):
    node = wait(label, lambda: control(label))
    print("Activating", label, node.get_role_name())
    owned(main)
    action = node.get_action_iface()
    if label == "Source file" or not action or not action.get_n_actions():
        focus(node)
        x("key", "Return")
    else:
        require(action.do_action(0), "Activation failed for " + label)
    time.sleep(0.25)


def field(label, before, after):
    # WebKitGTK includes the current textarea content in its enclosing label.
    # Accept only the entire expected label, with or without that exact value.
    node = wait(label, lambda: control(label, editor=True) or
                (control(label + " " + before, editor=True) if before else None))
    focus(node)
    require(value(node) == before, "Incorrect initial value for " + label)
    x("key", "ctrl+a")
    owned(main)
    x("type", "--delay", "18", after)
    wait("exact input for " + label, lambda: value(node) == after)
    print("Verified input for", label)


def file_dialog():
    window = x("getactivewindow")
    if window == main:
        return None
    owned(window)
    require(re.search(r"Open|Select|Choose", x("getwindowname", window)),
            "Unexpected file dialog")
    return window


def clipboard():
    return subprocess.check_output(["xclip", "-selection", "clipboard", "-target", "UTF8_STRING", "-out"],
                                   timeout=5, stderr=subprocess.DEVNULL)


def marker():
    data = b"unused outline fixture marker"
    subprocess.run(["xclip", "-selection", "clipboard", "-target", "UTF8_STRING", "-in"],
                   input=data, check=True, timeout=5, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    require(clipboard() == data, "Cannot initialize the isolated clipboard")
    return data


def copy(label, expected):
    marker()
    activate(label)
    wait("byte-for-byte " + label, lambda: clipboard() == expected)
    print(label, len(expected), "UTF-8 bytes, SHA256", sha(expected))


def refusal_shown():
    # An ARIA alert can expose its contents through the text interface of a
    # descendant instead of the alert's accessible name. Keep the entire message.
    for node in nodes():
        for text in (node.get_name(), value(node)):
            if text and " ".join(text.split()) == refusal:
                print("Verified stale warning in", node.get_role_name())
                return True
    return False


def exact_download():
    return list(downloads.iterdir()) == [download] and not download.is_symlink() and download.read_bytes() == edited


def choose(path):
    activate("Source file")
    picker = wait("native file picker", file_dialog)
    x("key", "ctrl+l")
    time.sleep(0.35)
    owned(picker)
    x("key", "ctrl+a")
    x("type", "--delay", "12", str(path))
    time.sleep(0.45)
    owned(picker)
    x("key", "Return")
    wait("picker return", lambda: x("getactivewindow") == main)


def refuse_export(label, path, change):
    require(not refusal_shown(), "An earlier warning is still visible")
    require(path.stat().st_size == len(change) and path.read_bytes() != change, "Expected an equal-size change")
    path.write_bytes(change)
    before = marker()
    activate(label)
    wait("stale file refusal", refusal_shown)
    require(not control("Copy edited file") and not control("Download edited copy"), "Stale exports remained")
    require(clipboard() == before and exact_download(), "Stale export changed clipboard or download")
    require(path.read_bytes() == change, "Stale export changed the source")
    print("Refused", label, "after an equal-size external edit. Both exports unavailable.")


def trial():
    global main
    main = wait("installed window", main_window, 60)
    activate("Settings")
    activate("Tools and terminal")
    activate("Offline skills")
    activate("Source outline")
    stamp = source.stat().st_mtime_ns
    choose(source)
    activate("Build outline")
    copy("Copy outline", outline.encode())
    # Further requests must reuse the cached File after TypeScript imports the worker again.
    field("Symbol filter", "", "draw")
    activate("Build outline")
    copy("Copy outline", filtered.encode())
    activate("Preview one declaration replacement")
    field("Declaration name", "", "Widget.draw")
    activate("Read declaration")
    field("Replacement (up to 64 KiB)", 'draw() { return "jade"; }', 'draw() { return "onyx"; }')
    require(not control("Copy edited file"), "Export available without a preview")
    activate("Preview replacement")
    copy("Copy edited file", edited)
    require(source.read_bytes() == original and not any(downloads.iterdir()), "Unexpected disk change before download")
    activate("Download edited copy")
    wait("106-byte edited download", exact_download)
    time.sleep(2)
    require(exact_download() and source.read_bytes() == original, "Download or original changed")
    print("Independent 106-byte copy, SHA256", sha(download.read_bytes()), "original SHA256", sha(original))
    refuse_export("Copy edited file", source, changed)

    # A second path forces a fresh picker selection while keeping the same filename,
    # byte count and modification time. The rebuilt outline must use the new text.
    revised = source.parent / "revised" / source.name
    revised.parent.mkdir()
    revision = changed.replace(b"clear", b"reset")
    revised.write_bytes(revision)
    os.utime(revised, ns=(stamp, stamp))
    require(revised.stat().st_size == len(original) and revised.stat().st_mtime_ns == stamp,
            "Revised file metadata differs")
    choose(revised)
    wait("old outline cleared", lambda: not control("Copy outline") and not refusal_shown())
    field("Symbol filter", "draw", "reset")
    activate("Build outline")
    copy("Copy outline", '"widget.ts" — 1 rows\n3 member Widget.reset'.encode())
    activate("Preview one declaration replacement")
    field("Declaration name", "", "Widget.reset")
    activate("Read declaration")
    field("Replacement (up to 64 KiB)", "reset() { return 7; }", "reset() { return 4; }")
    activate("Preview replacement")
    copy("Copy edited file", revision.replace(b"return 7", b"return 4"))
    require(revised.read_bytes() == revision and exact_download(), "Rebuilt preview changed files")
    external = revision.replace(b"jade", b"mint")
    refuse_export("Download edited copy", revised, external)
    owned(main)
    x("key", "alt+F4")
    require(app.wait(timeout=25) == 0, "Abnormal exit")
    require(source.read_bytes() == changed and revised.read_bytes() == external and exact_download(),
            "Unexpected source or edited copy after exit")
    council = json.loads(settings.read_text())
    require(not council["members"] and not council.get("local_joined") and not council["auto_run_commands"]
            and not council["auto_install_updates"], "Unexpected council settings")
    journals = list((profile / "conversations").glob("*.jsonl"))
    require(len(journals) == 1 and all(json.loads(line)["kind"] == "system"
            for line in journals[0].read_text().splitlines() if line.strip()), "Unexpected chat activity")
    print("Stale copy and download refused. Both external edits and the single valid download survived exit.")


app = subprocess.Popen([binary], cwd=root, env=app_env)
try:
    trial()
except Exception:
    # Report only control types, relevant synthetic labels and counts. No file or chat contents.
    try:
        snapshot = list(nodes())
        print("Accessible nodes", len(snapshot), "downloads", len(list(downloads.iterdir())))
        for node in snapshot:
            name = node.get_name() or ""
            if "selected file" in (name + " " + (value(node) or "")).casefold() or node.get_role_name() == "alert":
                print("Warning candidate", node.get_role_name(), "name bytes", len(name), "text bytes", len(value(node) or ""))
            if re.search("settings|tools and terminal|offline skills|source (file|outline)|declaration|"
                         "replacement|symbol filter|edited (copy|file)|choose file|build outline|copy outline", name, re.I):
                print(node.get_role_name(), name[:60], "focusable", node.get_state_set().contains(Atspi.StateType.FOCUSABLE))
    except GLib.Error:
        print("Accessible tree retired")
    raise
finally:
    if app.poll() is None:
        app.terminate()
        app.wait(timeout=10)
    Atspi.exit()
