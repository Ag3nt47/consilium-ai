"""Review one installed Consilium command on a disposable WebKitGTK desktop."""
import os
from pathlib import Path
import subprocess
import sys
import time

import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


env = os.environ
pid, binary, stage = sys.argv[1:]
root = Path.cwd()
require(env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
        and env.get("RUNNER_OS") == "Linux" and env.get("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai"
        and root.parent == Path(env["RUNNER_TEMP"]) and root.name.startswith("edit-proof-")
        and root / "profile" == Path(env["CONSILIUM_DATA"]) and binary == "/usr/bin/consilium"
        and stage in ("review", "run", "close") and os.getuid() != 0, "Invalid installed edit fixture")


def x(*args):
    return subprocess.check_output(["xdotool", *args], timeout=5, text=True, stderr=subprocess.DEVNULL).strip()


def until(label, read, seconds=45):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        require(Path("/proc", pid, "exe").resolve() == Path(binary), "Installed desktop exited")
        for _ in range(64):
            if not context.pending():
                break
            context.iteration(False)
        try:
            result = read()
            if result:
                return result
        except (GLib.Error, subprocess.CalledProcessError):
            pass
        time.sleep(0.25)
    raise RuntimeError("Timed out at " + label)


def children(node):
    return [child for i in range(node.get_child_count()) if (child := node.get_child_at_index(i))]


def walk(node=None):
    pending = [node] if node else [app for app in children(desktop) if app.get_process_id() == int(pid)]
    for _ in range(6000):
        if not pending:
            return
        part = pending.pop()
        yield part
        pending.extend(reversed(children(part)))
    raise RuntimeError("Accessibility scan exceeded the fixture bound")


def compact(text):
    return "".join((text or "").casefold().split())


def fields(node=None):
    for part in walk(node):
        yield compact(part.get_name())
        text = part.get_text_iface()
        if text:
            yield compact(Atspi.Text.get_text(text, 0, -1))


def find(label):
    matches = [p for p in walk() if "button" in p.get_role_name() and compact(p.get_name()) == compact(label)
               and p.get_state_set().contains(Atspi.StateType.ENABLED)]
    require(len(matches) <= 1, "Ambiguous " + label)
    return matches[0] if matches else None


def reviewed():
    global checks
    button = find("Run once")
    if not button:
        return None
    part = button.get_parent()
    for _ in range(30):
        if not part:
            break
        if compact(part.get_name()) == "reviewcommand" or part.get_role_name() == "dialog":
            text = "".join(fields(part))
            checks = [compact(label) in text for label in (
                "Review command", "Message " + env["REVIEW_EVENT"], "Command 1", "edit-file.sh", "widget.ts",
                env["REVIEW_DIGEST"], 'export const shade = "jade";', "---- replace with ----", env["REVIEW_CHANGE"])]
            return button if all(checks) else None
        part = part.get_parent()
    return None


def owned():
    require(x("getactivewindow") == window and x("getwindowpid", window) == pid and
            Path("/proc", pid, "exe").resolve() == Path(binary), "Wrong desktop window")


def press(label, get):
    button = until(label, get)
    owned()
    action = button.get_action_iface()
    require(action and action.get_n_actions() and action.do_action(0), "Could not press " + label)
    print("Activated", label, flush=True)


Atspi.init()
context = GLib.MainContext.default()
desktop = Atspi.get_desktop(0)
checks = []
try:
    window = until("Consilium window", lambda: x("search", "--all", "--onlyvisible", "--pid", pid,
                                                  "--name", "^Consilium$"), 65)
    require(window.isdigit(), "Expected one installed window")
    x("windowactivate", "--sync", window)
    if stage == "review":
        # CLI standby is process-local. Switch on this same loopback model in the desktop.
        press("Turn On Qwen", lambda: find("Turn On Qwen"))
        until("powered Qwen", lambda: find("Turn Off Qwen"))
        press("Waiting for you 1", lambda: find("Waiting for you 1"))
        until("one waiting command", lambda: "1waitingin1conversation" in "".join(fields()))
        press("Review command", lambda: find("Review command"))
        until("bound command", reviewed)
    elif stage == "run":
        press("Run once", reviewed)
    else:
        until("empty approval inbox", lambda: "nothingiswaitingforyou." in "".join(fields()) and
              not find("Review command") and not find("Run once"))
        owned()
        x("key", "alt+F4")
except Exception:
    print("Desktop stage", stage, "review checks", checks, flush=True)
    raise
finally:
    Atspi.exit()
