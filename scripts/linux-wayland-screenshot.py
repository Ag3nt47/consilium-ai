"""Exercise the installed editor on two artificial outputs. Never use an existing display."""
from contextlib import ExitStack
from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import re
import shutil
import socket
import sqlite3
import subprocess as sp
import sys
import time

from PIL import Image

WIDTH, HEIGHT = 1440, 960
GREEN = bytes.fromhex("337755ff")
BLUE = bytes.fromhex("2255aaff")
BINARY = Path("/usr/bin/consilium")


def require(ok, detail):
    if not ok:
        raise RuntimeError(detail)


def matches(size, pixels, width=WIDTH, height=HEIGHT):
    return (size == (2 * width, height) and
            pixels == (GREEN * width + BLUE * width) * height)


def matches_button(name, label):
    # Netrunner uppercases .btn text. Explicit Remove labels must still
    # identify the exact case-sensitive name saved by this conversation.
    return name == label or (label in ("Screenshot", "Take the picture", "Cut to", "Cover", "Add to the message")
                             and name == label.upper())


def self_test():
    row = GREEN + GREEN + BLUE + BLUE
    require(matches((4, 2), row * 2, 2, 2), "Reference failed")
    for size, data in (((2, 4), row * 2), ((4, 2), BLUE * 8),
                       ((4, 2), (BLUE * 2 + GREEN * 2) * 2),
                       ((4, 2), row * 2 + GREEN), ((4, 2), (row * 2)[:-1] + b"\x00")):
        require(not matches(size, data, 2, 2), "Bad capture accepted")
    print("Verified the reference and rejected wrong dimensions, missing or swapped outputs, extra bytes and changed alpha.")
    for label in ("Screenshot", "Take the picture", "Cut to", "Cover", "Add to the message"):
        require(matches_button(label, label) and matches_button(label.upper(), label)
                and not matches_button(label.upper() + " EXTRA", label), "Wrong button label")
    require(not matches_button("REMOVE SCREEN.PNG", "Remove screen.png"), "Changed filename accepted")
    print("Verified the five button labels in original and uppercase form and rejected suffixes and a changed filename.")


def pixels_match(data):
    with Image.open(BytesIO(data)) as image:
        return (image.format == "PNG" and image.size == (2 * WIDTH, HEIGHT) and
                image.n_frames == 1 and matches(image.size, image.convert("RGBA").tobytes()))


def isolated(root):
    env = os.environ
    runtime = Path(env["XDG_RUNTIME_DIR"])
    require(env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and env.get("RUNNER_OS") == "Linux" and env.get("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai"
            and os.geteuid() != 0 and [name for _, name in socket.if_nameindex()] == ["lo"]
            and root.parent == Path(env["RUNNER_TEMP"]).resolve() and root.name.startswith("wayland-")
            and Path.home() == root / "home" and not (Path.home() / ".config" / "consilium").exists()
            and runtime == root / "runtime" and runtime.stat().st_mode & 0o777 == 0o700
            and not any(runtime.glob("wayland-*")) and env.get("DBUS_SESSION_BUS_ADDRESS")
            and all(key not in env for key in ("DISPLAY", "WAYLAND_DISPLAY", "SWAYSOCK")),
            "Requires an isolated hosted runner with no inherited display")
    require(shutil.which("grim") == "/usr/bin/grim" and not shutil.which("gnome-screenshot")
            and not shutil.which("spectacle"), "Expected only the packaged Wayland helper")
    for var in ("DATA_HOME", "CONFIG_HOME", "CACHE_HOME", "STATE_HOME"):
        (root / var).mkdir()
        env["XDG_" + var] = str(root / var)
    env.update(GDK_BACKEND="wayland", XDG_SESSION_TYPE="wayland", LIBGL_ALWAYS_SOFTWARE="1",
               WEBKIT_DISABLE_COMPOSITING_MODE="1", WEBKIT_DISABLE_DMABUF_RENDERER="1")
    return runtime


def ipc(*args):
    return json.loads(sp.check_output(["swaymsg", "-r", *args], timeout=5))


def issue(command):
    response = ipc(command)
    require(response and all(result["success"] for result in response), "Sway command failed")


def views():
    stack = [ipc("-t", "get_tree")]
    while stack:
        item = stack.pop()
        stack.extend(item["nodes"] + item["floating_nodes"])
        if item.get("pid") and item.get("visible"):
            yield item


def run(root, stack):
    os.umask(0o077)
    runtime = isolated(root)
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib

    running = []
    context = GLib.MainContext.default()

    def start(*args, **kwargs):
        proc = sp.Popen(args, cwd=root, **kwargs)
        running.append(proc)

        def stop():
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=8)

        stack.callback(stop)
        return proc

    def wait(label, condition, seconds=20):
        limit = time.monotonic() + seconds
        while time.monotonic() < limit:
            for proc in running:
                require(proc.poll() is None, f"{proc.args[0]} exited before {label} ({proc.returncode})")
            for _ in range(48):
                if not context.pending():
                    break
                context.iteration(False)
            try:
                result = condition()
                if result:
                    return result
            except GLib.Error:
                pass  # A replaced UI subtree can disappear mid-read.
            time.sleep(0.035)
        raise TimeoutError(label)

    config = root / "sway.conf"
    config.write_text("xwayland disable\ndefault_border none\nfocus_follows_mouse no\n")
    sway = start("sway", "-c", str(config), env=dict(os.environ, WLR_BACKENDS="headless",
                 WLR_HEADLESS_OUTPUTS="2", WLR_RENDERER="pixman", WLR_LIBINPUT_NO_DEVICES="1"))
    channel, = wait("private Sway IPC", lambda: list(runtime.glob(f"sway-ipc.*.{sway.pid}.sock")))
    display, = wait("private Wayland socket", lambda: [p for p in runtime.glob("wayland-*") if p.is_socket()])
    os.environ.update(SWAYSOCK=str(channel), WAYLAND_DISPLAY=display.name)

    def outputs():
        names = [o["name"] for o in ipc("-t", "get_outputs")]
        return sorted(names) if len(names) == 2 else None

    left, right = wait("both outputs", outputs)
    for index, name in enumerate((left, right)):
        require(re.fullmatch(r"HEADLESS-\d+", name), "Unexpected output")
        issue(f"output {name} mode --custom {WIDTH}x{HEIGHT} pos {index * WIDTH} 0 scale 1")

    def layout():
        actual = sorted((o["name"], o["rect"]["x"], o["rect"]["y"], o["rect"]["width"],
                         o["rect"]["height"], o["scale"]) for o in ipc("-t", "get_outputs") if o["active"])
        return actual == [(left, 0, 0, WIDTH, HEIGHT, 1), (right, WIDTH, 0, WIDTH, HEIGHT, 1)]

    wait("two adjacent outputs", layout)
    require(not list(views()), "Unexpected initial window")
    # wlroots headless seats lack an input device. Attach a keyboard to this
    # private compositor before GTK starts, then keep it idle throughout.
    start("wtype", "-k", "Shift_L", "-s", "300000")
    wait("private keyboard", lambda: any(i["type"] == "keyboard" for i in ipc("-t", "get_inputs")))
    start("swaybg", "-o", left, "-c", "#337755", "-o", right, "-c", "#2255aa")
    wait("solid backgrounds", lambda: pixels_match(sp.check_output(["/usr/bin/grim", "-"], timeout=8)))
    print(f"Stock grim captured {left} and {right}, each {WIDTH} by {HEIGHT}, with exact opaque colors.")

    profile, project = root / "profile", root / "project"
    profile.mkdir()
    project.mkdir()
    chats = profile / "conversations"
    raw = profile / "screen-shot"
    opts = dict(os.environ, CONSILIUM_DATA=str(profile), CONSILIUM_SKILLS_DIR=str(profile / "skills"))
    council = profile / "council.json"
    council.write_text(json.dumps(dict(members=[], auto_install_updates=False, auto_update_agent_clis=False,
                                       auto_continue=False, auto_run_commands=False, auto_local_backup=False)))
    storage = root / "DATA_HOME" / "io.github.ag3nt47.consilium" / "localstorage"
    storage.mkdir(parents=True)
    db = sqlite3.connect(storage / "tauri_localhost_0.localstorage")
    db.execute("CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL ON CONFLICT FAIL)")
    prefs = dict(autoUpdate=False, autoApplyUi=False, bingWallpaper=False, effects=False)
    db.execute("INSERT INTO ItemTable VALUES(?, ?)", ("consilium.prefs", json.dumps(prefs).encode("utf-16le")))
    db.commit()
    db.close()
    sp.run([BINARY, "new", "Paint trial", "--folder", project], env=opts, cwd=root,
           timeout=15, check=True, stdout=sp.DEVNULL)
    journal, = chats.glob("*.jsonl")
    target = journal.with_suffix(".files")
    require(not target.exists() and not raw.exists(), "Expected a fresh profile")

    Atspi.init()
    stack.callback(Atspi.exit)
    desktop = Atspi.get_desktop(0)
    opts["GTK_MODULES"] = "atk-bridge"
    diagnostics = root / "gtk-errors"
    with diagnostics.open("xb") as errors:
        app = start(BINARY, env=opts, stdout=sp.DEVNULL, stderr=errors)

    def window():
        visible = list(views())
        require(Path(f"/proc/{app.pid}/exe").resolve() == BINARY, "Wrong executable")
        if not visible:
            return None
        view, = visible
        require(view["pid"] == app.pid and view["shell"] == "xdg_shell", "Wrong Wayland window")
        return view

    def children(node):
        for index in range(node.get_child_count()):
            child = node.get_child_at_index(index)
            if child:
                yield child

    def button(label, describe=False):
        nodes = [node for node in children(desktop) if node.get_process_id() == app.pid]
        if describe:
            print("Installed accessibility roots", len(nodes))
        found = []
        for visited in range(3500):
            if not nodes:
                if describe:
                    print("Accessible nodes", visited)
                require(len(found) <= 1, "Ambiguous control")
                return found[0] if found else None
            node = nodes.pop()
            role = node.get_role_name()
            name = " ".join((node.get_name() or "").split())
            description = node.get_description() or ""
            if describe and (name in ("Screenshot", "Add Button/Feature", "Attach clipboard image", "Take the picture")
                             or "screenshot" in name.lower() or description == "Take a picture of the screen for this message"):
                print("Fixture match", role, len(name), "enabled", node.get_state_set().contains(Atspi.StateType.ENABLED))
            if "button" in role and matches_button(name, label) and node.get_state_set().contains(Atspi.StateType.ENABLED):
                found.append(node)
            nodes.extend(children(node))
        raise RuntimeError("Accessibility tree limit")

    def activate(label):
        try:
            control = wait(label, lambda: button(label), 45)
        except TimeoutError:
            # Only fixture state, role names and predefined diagnostic categories.
            lines = diagnostics.read_text(errors="replace").lower()
            tags = ("webkit", "panic", "wayland", "display", "gtk", "critical", "seat",
                    "keyboard", "permission denied", "x11", "error", "egl", "failed", "atk")
            print("Diagnostics", {tag: lines.count(tag) for tag in tags if tag in lines})
            print("Journal records", len(journal.read_text().splitlines()))
            button(label, describe=True)
            raise
        require(window(), "No installed window")
        action = control.get_action_iface()
        require(action and action.get_n_actions() and action.do_action(0), "Cannot activate " + label)
        print("Activated", label)

    wait("native installed window", window, 45)
    activate("Screenshot")
    activate("Take the picture")
    wait("window hidden", lambda: not window(), 5)
    wait("window returned", window)
    wait("screenshot editor", lambda: button("Cut to") and button("Cover"))
    require(raw.is_dir() and not any(raw.iterdir()) and not target.exists(), "Raw file retained or early save")
    print("Verified the native Wayland window hid and returned. Raw files removed before export.")
    activate("Add to the message")
    attached, = wait("one attached PNG", lambda: list(target.glob("*.png")))
    require(re.fullmatch(r"[a-f0-9]{8}-screen-\d{4}(-\d{2}){5}\.png", attached.name), "Wrong filename")
    wait("unsent draft", lambda: button("Remove " + attached.name[9:]))
    before = attached.read_bytes()
    require(pixels_match(before), "Draft differs from the two synthetic outputs")
    # Ask only this xdg-shell client to close through the compositor.
    issue(f'[con_id={window()["id"]}] kill')
    require(app.wait(timeout=20) == 0, "Abnormal exit")
    require(layout() and not list(views()) and list(chats.glob("*.jsonl")) == [journal]
            and list(chats.glob("*.files")) == [target] and list(target.iterdir()) == [attached]
            and not any(raw.iterdir()) and attached.read_bytes() == before, "Unexpected files or output after exit")
    for line in journal.read_text().splitlines():
        event = json.loads(line)
        require(event["kind"] == "system" and event["conversation"] == journal.stem, "Message entered chat")
    saved = json.loads(council.read_text())
    require(not saved["members"] and not saved.get("local_joined") and saved["auto_install_updates"] is False
            and saved["auto_run_commands"] is False, "Unexpected Council settings")
    return dict(outputs=2, width=2 * WIDTH, height=HEIGHT, checked_pixels=2 * WIDTH * HEIGHT,
                unsent_attachments=1, chat_messages=0, png_sha256=sha256(before).hexdigest())


if __name__ == "__main__":
    if sys.argv[1:] == ["--self-test"]:
        self_test()
    else:
        folder, = sys.argv[1:]
        with ExitStack() as cleanup:
            receipt = run(Path(folder).resolve(), cleanup)
        print(json.dumps(receipt, sort_keys=True))
