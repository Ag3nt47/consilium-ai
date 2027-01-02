"""Exercise optional reassembly images in a disposable, offline installed Linux desktop."""
from base64 import b64decode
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
from gi.repository import Atspi, GLib


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def command(*args, **opts):
    return subprocess.check_output(args, text=True, timeout=15, **opts).strip()


def x(*args):
    return command("xdotool", *args)


base, = sys.argv[1:]
base = Path(base).resolve()
env = os.environ
require(env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
        and env.get("RUNNER_OS") == "Linux" and env.get("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai"
        and os.geteuid() != 0 and [name for _, name in socket.if_nameindex()] == ["lo"]
        and base.parent == Path(env["RUNNER_TEMP"]).resolve() and base.name.startswith("deconstruct-images-")
        and Path.home() == base / "home"
        and env.get("DISPLAY") and env.get("XAUTHORITY") and env.get("DBUS_SESSION_BUS_ADDRESS"),
        "Disposable loopback-only hosted runner required")
require(re.search(r"window id # 0x[1-9a-f]", command("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        and not re.search(r"0x[0-9a-f]+", command("xprop", "-root", "_NET_CLIENT_LIST")),
        "Expected an empty managed Xvfb display")

os.umask(0o077)
project = base / "gallery"
project.mkdir()
output = project / "reassembled" / "gallery"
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
(data / "features.json").write_text(json.dumps({"deconstruct": True}))
(data / "council.json").write_text(json.dumps(dict(members=[], default_access="chat", default_workspace=str(project),
                                                   auto_install_updates=False, auto_update_agent_clis=False,
                                                   auto_update_switchblade=False, auto_continue=False,
                                                   auto_run_commands=False, auto_local_backup=False)))

# Five independently encoded 2x2 colour swatches. The two GIFs have equal size.
images = {
    "mark.png": b64decode("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACAQMAAABIeJ9nAAAAA1BMVEVkle06Kb68AAAADElEQVQI12NgYGAAAAAEAAEnNCcKAAAAAElFTkSuQmCC"),
    "sky.jpeg": b64decode(
        "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAMCAgICAgMCAgIDAwMDBAYEBAQEBAgGBgUGCQgKCgkICQkKDA8MCgsO"
        "CwkJDRENDg8QEBEQCgwSExIQEw8QEBD/2wBDAQMDAwQDBAgEBAgQCwkLEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQ"
        "EBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBD/wAARCAACAAIDAREAAhEBAxEB/8QAFAABAAAAAAAAAAAAAAAAAAAA"
        "Bv/EABQQAQAAAAAAAAAAAAAAAAAAAAD/xAAVAQEBAAAAAAAAAAAAAAAAAAAHCP/EABQRAQAAAAAAAAAAAAAAAAAA"
        "AAD/2gAMAwEAAhEDEQA/AFaixU//2Q=="),
    "tile.GIF": b64decode("R0lGODlhAgACAPAAAGSV7QAAACH5BAAAAAAALAAAAAACAAIAAAIChFEAOw=="),
    "sky.webp": b64decode("UklGRjYAAABXRUJQVlA4ICoAAACQAQCdASoCAAIAAgA0JaACdLoAA5gA/t7WP/M0fpN9Ju/H/wG6+LV/AAA="),
}
change = b64decode("R0lGODlhAgACAPAAAPqAcgAAACH5BAAAAAAALAAAAAACAAIAAAIChFEAOw==")
require(len(change) == len(images["tile.GIF"]) and change != images["tile.GIF"], "Bad replacement image")
excluded = {"broken.png": b"not an image", "sound.wav": b"RIFF\x00\x00\x00\x00WAVE",
            "large.jpg": images["sky.jpeg"] + bytes(2 * 1024 * 1024), "secrets.jpg": images["sky.jpeg"]}
page = "".join(f'<img src="{path}">\n' for path in [*images, "mark.png", *excluded, "alias.png"]).encode()
inputs = {**images, **excluded, "index.html": page, "other.html": b'<img src="other.png">', "other.png": images["mark.png"]}
for path, content in inputs.items():
    (project / path).write_bytes(content)
(project / "tile.GIF").chmod(0o700)
(project / "alias.png").symlink_to("mark.png")


def digest(content):
    return sha256(content).hexdigest()[:32]


def plan_digest():
    listing = digest(page) + " index.html\n"
    for path, content in sorted(images.items()):
        listing += f"image {digest(content)} {path}\n"
    return digest(listing.encode())


def read_map():
    maps = list((data / "deconstructions").glob("????????????.json"))
    require(len(maps) <= 1, "Unexpected second map")
    if not maps:
        return None
    result = json.loads(maps[0].read_text())
    require(result["name"] == "gallery" and result["source"]["root"] == str(project)
            and result["id"] == maps[0].stem and {f["path"] for f in result["files"]} == {"index.html", "other.html"},
            "Unexpected map or source")
    chosen = next(f for f in result["files"] if f["path"] == "index.html")
    require(set(chosen["beside"]) == {*images, *excluded, "alias.png"} and chosen["hash"] == digest(page),
            "The map missed an image or a rejected candidate")
    return result


def journal():
    return [json.loads(line) for line in (data / "conversations" / (mapped["conversation"] + ".jsonl")).read_text().splitlines()]


def questions():
    return list((data / "feature-asks").glob("*.json"))


def pending():
    files = questions()
    require(len(files) <= 1, "Multiple approvals")
    if not files:
        return None
    saved = json.loads(files[0].read_text())
    expected = dict(copy=mapped["id"], name="gallery", chosen=["index.html"], goal="", images=4, files=5,
                    bytes=len(page) + sum(map(len, images.values())), digest=plan_digest(), to=str(output))
    words = (f"[HUMAN_ONLY] Deconstruct and reassemble: make the new folder {output} and copy 5 files of gallery "
             f"(1 KB, list {plan_digest()[:12]}) into it. Parts: index.html, with what they need. "
             f"Includes 4 referenced images with any embedded metadata. Nothing is run (once, ask {files[0].stem})")
    require(saved["feature"] == "deconstruct" and saved["conversation"] == mapped["conversation"]
            and saved["action"] == expected and saved["request"] == words,
            "Wrong destination, selection, count, size, digest, mark or conversation")
    return saved["request"]


def verify_output():
    paths = list(output.rglob("*"))
    require({p.name for p in paths} == {*images, "index.html", "REASSEMBLY.md"}
            and all(p.parent == output and p.is_file() and not p.is_symlink() for p in paths)
            and not output.is_symlink() and not output.parent.is_symlink(), "Unexpected output tree")
    for path, content in {**images, "index.html": page}.items():
        copy = output / path
        require(copy.read_bytes() == content and not copy.stat().st_mode & 0o111, "Changed or executable output")
    note = (output / "REASSEMBLY.md").read_text()
    require("includes 4 referenced images" in note and "index.html names sound.wav" in note
            and "Nothing in here was run or installed" in note, "Unexpected reassembly report")
    require(all((project / path).read_bytes() == expected for path, expected in inputs.items())
            and (project / "alias.png").readlink() == Path("mark.png"), "Inputs changed")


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
    return all(norm(item) in combined for item in labels)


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
    time.sleep(0.4)


def activate(label, pattern, roles=("push button",)):
    def locate():
        matches = find(pattern, roles)
        require(len(matches) <= 1, "Ambiguous control for " + label)
        return matches[0] if matches else None
    item = until(label, locate)
    if item.get_role_name() == "check box":
        require(not item.get_state_set().contains(Atspi.StateType.CHECKED), "Expected an unchecked " + label)
    press(item, label)


def approve_once():
    request = pending()
    require(request and not output.parent.exists(), "Missing request or premature copy")
    mark = questions()[0].stem
    until("approval card details", lambda: visible(str(output), "copy 5 files of gallery", plan_digest()[:12],
          "Includes 4 referenced images", "index.html", "once, ask " + mark))

    def review():
        # WebKit renders the exact request in the transcript and again in the
        # waiting tray. A tray button may be a sibling of the text section.
        # Read the bounded client tree in document order, requiring the full
        # card directly before each pair of controls. Never press both.
        expected = norm("REQUEST: " + request)
        buttons = []
        card = None
        for item in controls():
            name = norm(item.get_name() or value(item)).rstrip("\ufffc")
            if name.startswith("request:"):
                if name != expected:
                    mismatch = next((i for i, (x, y) in enumerate(zip(name, expected)) if x != y),
                                    min(len(name), len(expected)))
                    print("Unexpected card lengths and first mismatch", len(name), len(expected), mismatch)
                    raise RuntimeError("Unrelated request text")
                require(card is None, "Another card appeared before the controls")
                card = "approve"
            if item.get_role_name() != "push button":
                continue
            if name in ("approvethisrequest", "denythisrequest") or card is not None:
                require(card and name == card + "thisrequest"
                        and item.get_state_set().contains(Atspi.StateType.ENABLED), "Unexpected card actions")
                if card == "approve":
                    buttons.append(item)
                    card = "deny"
                else:
                    card = None
        require(card is None and len(buttons) <= 2, "Incomplete or excessive request controls")
        return buttons[0] if buttons else None

    target = until("approval control for the reviewed request", review)
    events = journal()
    require([line for e in events for line in e["text"].splitlines()
             if line.startswith("REQUEST:")] == ["REQUEST: " + request]
            and not any(e["sender"] == "human" for e in events)
            and not output.parent.exists() and pending() == request, "Changed or answered card")
    press(target, "Approve this request")
    until("approved output", lambda: any("Put 5 files of gallery together in " + str(output) in e["text"]
          and "every link between the files leads to a file in the copy" in e["text"] for e in journal()))
    require([e["text"] for e in journal() if e["sender"] == "human"] == ["Approved: " + request],
            "Unexpected human activity")


def trial():
    global mapped
    x("windowactivate", "--sync", window)
    # WebKitGTK exposes the sidebar button with aria-haspopup="dialog" as a combo box.
    activate("Control Room", r"controlroom(?:\d+needyou)?(?:\d+working)?", ("combo box", "push button"))
    activate("Deconstruct", "deconstruct(?:on|ready)?")
    activate("Take apart", "takeapart")
    mapped = until("saved project map", read_map)
    print("Two parts, four formats, duplicate reference and five excluded candidates verified")
    activate("Put together", "puttogether", ("page tab", "push button"))
    activate("index.html", r"index\.html", ("check box",))
    until("text-only plan", lambda: visible("Build order: 1 files", "index.html names mark.png"))
    require(not visible("Images in the copy") and not questions() and not output.parent.exists(),
            "Images or copy enabled by default")
    activate("Include referenced images", "includereferencedimages", ("check box",))
    until("selected image names", lambda: visible("Images in the copy (4)", "Build order: 5 files",
          *(path + " · 1 KB" for path in images), "index.html names sound.wav"))
    print("Verified text-only default and four-image preview")
    before = plan_digest()
    (project / "tile.GIF").write_bytes(change)
    images["tile.GIF"] = inputs["tile.GIF"] = change
    require(plan_digest() != before, "Unchanged digest")
    copy = r"copythemtoanewfolder(?:…|\.\.\.)"
    activate("Check stale preview", copy)
    until("stale preview warning", lambda: visible("The files changed since the preview"))
    require(not questions() and not output.parent.exists(), "Stale preview produced an approval or copy")
    print("Same-size GIF edit refused before approval")
    activate("Refresh preview", "refreshpreview")
    until("updated preview", lambda: visible("Images in the copy (4)") and not visible("The files changed since the preview"))
    activate("Request reviewed copy", copy)
    until("one exact new request", pending)
    activate("Done", "done")
    if find("closethecontrolroom", ("push button",)):
        activate("Close the Control Room", "closethecontrolroom")
    approve_once()
    verify_output()
    print("One approval, five byte-exact non-executable files and note. No unselected or excluded assets.")
    owned()
    x("key", "alt+F4")
    require(client.wait(timeout=25) == 0, "Unexpected app exit")
    verify_output()
    print("Clean exit and source recheck passed")


Atspi.init()
desktop = Atspi.get_desktop(0)
context = GLib.MainContext.default()
try:
    command(binary, "new", "Swatches", cwd=base, env=options)
    client, window = launch(data, options)
    trial()
except Exception:
    if "client" in globals() and client.poll() is None:
        try:
            items = list(controls())
            print("Accessible nodes", len(items), "saved requests", len(questions()), "output exists", output.exists())
            for item in items:
                name = norm(item.get_name() or value(item))
                match = re.search(r"controlroom|deconstruct|takeapart|puttogether|includereferencedimages|imagesinthecopy"
                                  r"|buildorder|approvethisrequest|index\.html|copythemto|changed|nothingwas|refreshpreview"
                                  r"|projectfolder|notdone|failed|turnedoff|switchedoff|images|done|ask|denied", name)
                if match:
                    print(item.get_role_name(), match.group(0), "label length", len(name),
                          "enabled", item.get_state_set().contains(Atspi.StateType.ENABLED))
        except GLib.Error:
            print("Accessibility tree retired")
    raise
finally:
    for app in reversed(apps):
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)
    Atspi.exit()
