"""Installed Linux clipboard regression for #892. Run only via the private Xvfb job."""
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import subprocess as sp
import sys
import time

if not (__debug__ and os.environ.get("GITHUB_ACTIONS") == "true"
        and os.environ.get("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai"
        and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
        and Path.home().name.startswith("isolated-clipboard.")
        and Path(os.environ["XAUTHORITY"]).is_file()
        and os.environ.get("DBUS_SESSION_BUS_ADDRESS")):
    raise SystemExit("Requires a disposable hosted X11 session with a private bus")
os.umask(0o077)

import gi
gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, Gdk, GdkPixbuf, GLib, Gtk
from PIL import Image

COLORS = {"cancel": 0xb71455ff, "switch": 0x2277baff, "accept": 0x339955ff}
ORIGINAL, OTHER = "Alder image", "Cedar image"
ATTACH = "Attach clipboard image"
CANCEL = "Cancel clipboard attachment"
REMOVE = "Remove clipboard-1.png"
BINARY = "/usr/bin/consilium"
HOME = Path.home()
PROFILE = HOME / "profile"
CHATS = PROFILE / "conversations"


def selection_owner(case):
    # Block only this owner. The separate desktop driver must confirm the
    # intended UI state before permitting the native image request to finish.
    owner = Gtk.Invisible()
    owner.realize()
    picture = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, True, 8, 51, 34)
    picture.fill(COLORS[case])

    def supply(widget, data, info, stamp):
        start = time.monotonic()
        Path("asked").touch(exist_ok=False)
        while not Path("release").exists():
            if time.monotonic() - start > 8:
                os._exit(2)
            time.sleep(0.01)
        time.sleep(max(0, 2 - (time.monotonic() - start)))
        if not data.set_pixbuf(picture):
            os._exit(3)
        Path("supplied").write_text(str(time.monotonic() - start))

    owner.connect("selection-get", supply)
    Gtk.selection_add_target(owner, Gdk.SELECTION_CLIPBOARD,
                             Gdk.Atom.intern("image/png", False), 0)
    assert Gtk.selection_owner_set(owner, Gdk.SELECTION_CLIPBOARD, Gdk.CURRENT_TIME)
    Path("ready").touch()
    Gtk.main()


def run(*args):
    return sp.check_output(args, text=True, timeout=12).strip()


def until(label, test, seconds=8):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        assert app.poll() is None, "Consilium exited before " + label
        while GLib.MainContext.default().iteration(False):
            pass
        result = test()
        if result:
            return result
        time.sleep(0.05)
    buttons = controls()
    print("Accessible nodes:", visited, "buttons:", len(buttons),
          "fixture labels:", [s for s in (ATTACH, CANCEL, REMOVE, "Chat Selection", ORIGINAL, OTHER)
                               if find(s, buttons) is not None])
    raise TimeoutError(label)


def controls():
    # Descend only through the accessible application for the verified PID.
    global visited
    visited = 0
    result = []
    desk = Atspi.get_desktop(0)
    stack = []
    for i in range(desk.get_child_count()):
        root = desk.get_child_at_index(i)
        if root and root.get_process_id() == app.pid:
            stack.append(root)
    while stack:
        item = stack.pop()
        visited += 1
        assert visited <= 2500
        try:
            # WebKit maps the HTML button with aria-haspopup=menu to a
            # popup role. Inspect actionable controls and its exact native
            # description as well as the rendered label.
            role = item.get_role_name()
            classes = ((item.get_attributes() or {}).get("class") or "").split()
            description = item.get_description() or ""
            if ("chat-select-btn" in classes or
                    description in ("Chat Selection · Current: " + ORIGINAL,
                                    "Chat Selection · Current: " + OTHER)):
                result.append(("Chat Selection", item))
            elif role in ("push button", "button", "toggle button", "menu item", "push button menu",
                          "combo box", "menu", "popup menu", "menu button") or "conv" in classes:
                name = " ".join((item.get_name() or "").split())
                if not name and description in (ORIGINAL, OTHER):
                    name = description
                if name:
                    result.append((name, item))
            for i in range(item.get_child_count()):
                child = item.get_child_at_index(i)
                if child:
                    stack.append(child)
        except GLib.Error:
            # WebKit may have replaced this subtree during an update.
            return []
    return result


def find(label, items):
    matches = [item for name, item in items if name == label or
               (label == "Chat Selection" and name.lower().startswith("chat selection"))]
    assert len(matches) <= 1, "Ambiguous control: " + label
    return matches[0] if matches else None


def click(label):
    button = until(label, lambda: find(label, controls()))
    assert button.get_state_set().contains(Atspi.StateType.ENABLED), "Disabled: " + label
    if label == "Chat Selection":
        # A native popup's first action can be "show menu" instead of "click".
        # Click the center of the identified control in this app's own window.
        window = run("xdotool", "getactivewindow")
        assert run("xdotool", "getwindowpid", window) == str(app.pid)
        box = Atspi.Component.get_extents(button, Atspi.CoordType.SCREEN)
        assert box.width > 0 and box.height > 0
        x, y = box.x + box.width // 2, box.y + box.height // 2
        assert 0 < x < 1460 and 0 < y < 1100
        run("xdotool", "mousemove", str(x), str(y), "click", "1", "mousemove", "1", "1")
    else:
        assert Atspi.Action.do_action(button, 0), "Action failed: " + label


def active(title, pending=False, attached=False):
    items = controls()
    return (find("Rename conversation: " + title, items) is not None
            and find(ATTACH, items) is not None
            and bool(find(CANCEL, items)) == pending
            and bool(find(REMOVE, items)) == attached)


def journals():
    logs = sorted(CHATS.glob("*.jsonl"))
    assert set(logs) == set(logs_at_start), "Conversation identities changed"
    startup = False
    for log in logs:
        for row in log.read_text().splitlines():
            event = json.loads(row)
            assert event["conversation"] == log.stem and event["kind"] == "system", "Unexpected message"
            if "startup check" in event["text"].lower():
                startup = True
    return startup


def attachments():
    return {path for folder in CHATS.glob("*.files") for path in folder.rglob("*") if path.is_file()}


def verify_file(path, case):
    assert path.parent == CHATS / (original_id + ".files")
    assert re.fullmatch(r"[a-f0-9]{8}-clipboard-1\.png", path.name)
    with Image.open(path) as image:
        assert (image.format, image.mode, image.size) == ("PNG", "RGBA", (51, 34))
        assert image.tobytes() == COLORS[case].to_bytes(4, "big") * (51 * 34)
    return hashlib.sha256(path.read_bytes()).hexdigest()


def trial(case):
    folder = HOME / case
    folder.mkdir()
    owner = sp.Popen([sys.executable, str(Path(__file__).resolve()), "--owner", case], cwd=folder)
    try:
        until("GTK selection owner", (folder / "ready").exists)
        click(ATTACH)
        until("native PNG request", (folder / "asked").exists)
        until("pending control", lambda: active(ORIGINAL, pending=True))
        if case == "cancel":
            click(CANCEL)
            until("cancel before image delivery", lambda: active(ORIGINAL))
        if case == "switch":
            for title in (OTHER, ORIGINAL):
                click("Chat Selection")
                click(title)
                until("opened " + title, lambda: active(title))
        assert attachments() == set(accepted)
        assert owner.poll() is None and not (folder / "supplied").exists()
        (folder / "release").touch()
        until("GTK PNG delivery", lambda: (folder / "supplied").exists() and (folder / "supplied").stat().st_size)
        seconds = float((folder / "supplied").read_text())
        assert 2 <= seconds < 4, "Image delay outside the controlled interval"
        if case == "accept" or mode == "control":
            paths = until("new file for " + case, lambda: attachments() - set(accepted))
            assert len(paths) == 1
            path, = paths
            accepted[path] = (case, verify_file(path, case))
        until("final draft " + case, lambda: active(ORIGINAL, attached=case == "accept"))
        time.sleep(1.5)
        assert attachments() == set(accepted), "Unexpected late image"
        assert owner.poll() is None and journals()
        print("%s %s: %.3fs delay, %d total PNGs, zero sends" % (mode, case, seconds, len(accepted)))
    finally:
        if owner.poll() is None:
            owner.terminate()
        owner.wait(timeout=5)


def main():
    global app, mode, visited, logs_at_start, original_id, accepted
    mode, = sys.argv[1:]
    assert mode in ("control", "candidate")
    assert not re.search(r"0x[0-9a-f]+", run("xprop", "-root", "_NET_CLIENT_LIST"))
    assert re.search(r"window id # 0x[1-9a-f]", run("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
    assert Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).get_owner() is None
    visited, accepted = 0, {}
    PROFILE.mkdir()
    for key in ("CONFIG_HOME", "CACHE_HOME", "RUNTIME_DIR", "DATA_HOME", "STATE_HOME"):
        (HOME / key).mkdir()
        os.environ["XDG_" + key] = str(HOME / key)
    os.environ.update(CONSILIUM_DATA=str(PROFILE), CONSILIUM_SKILLS_DIR=str(PROFILE / "skills"),
                      GDK_BACKEND="x11", WEBKIT_DISABLE_DMABUF_RENDERER="1",
                      WEBKIT_DISABLE_COMPOSITING_MODE="1", LIBGL_ALWAYS_SOFTWARE="1",
                      http_proxy="http://127.0.0.1:1", https_proxy="http://127.0.0.1:1")
    storage = HOME / "DATA_HOME/io.github.ag3nt47.consilium/localstorage"
    storage.mkdir(parents=True)
    db = sqlite3.connect(storage / "tauri_localhost_0.localstorage")
    db.execute("CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL ON CONFLICT FAIL)")
    prefs = dict(autoUpdate=False, autoApplyUi=False, bingWallpaper=False, effects=False)
    db.execute("INSERT INTO ItemTable VALUES (?,?)", ("consilium.prefs", json.dumps(prefs).encode("utf-16le")))
    db.commit()
    db.close()
    (PROFILE / "council.json").write_text(json.dumps(dict(
        members=[], auto_install_updates=False, auto_update_agent_clis=False, auto_continue=False,
        auto_run_commands=False, auto_local_backup=False)))
    for title in (OTHER, ORIGINAL):
        project = HOME / title
        project.mkdir()
        run(BINARY, "new", title, "--folder", str(project))
    logs_at_start = list(CHATS.glob("*.jsonl"))
    assert len(logs_at_start) == 2 and not attachments()
    ids = {json.loads(log.with_suffix(".json").read_text())["title"]: log.stem for log in logs_at_start}
    assert set(ids) == {ORIGINAL, OTHER}
    original_id = ids[ORIGINAL]
    Atspi.init()
    Atspi.get_desktop(0)
    os.environ["GTK_MODULES"] = "atk-bridge"
    app = sp.Popen([BINARY], cwd=HOME, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    try:
        assert Path("/proc/%d/exe" % app.pid).resolve() == Path(BINARY).resolve()
        until("startup note", journals, 45)
        until("original conversation and clipboard control", lambda: active(ORIGINAL), 25)
        for title in (OTHER, ORIGINAL):
            click("Chat Selection")
            click(title)
            until("preflight opened " + title, lambda: active(title))
        print("Verified both native chat selections.")
        for case in COLORS:
            trial(case)
        window = run("xdotool", "getactivewindow")
        assert run("xdotool", "getwindowpid", window) == str(app.pid)
        run("xdotool", "key", "alt+F4")
        assert app.wait(timeout=12) == 0
        assert journals() and attachments() == set(accepted)
        assert len(accepted) == (3 if mode == "control" else 1)
        for path, (case, digest) in accepted.items():
            assert verify_file(path, case) == digest
            print(case, "1734 exact RGBA pixels after normal shutdown, SHA256", digest)
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=5)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--owner":
        selection_owner(sys.argv[2])
    else:
        main()
