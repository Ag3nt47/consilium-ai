"""Installed Windows storyline with a scripted control or a local model and scripted acknowledgment."""
import asyncio
import copy
import ctypes
import hashlib
import importlib.metadata
import json
import os
import re
import socket
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

PILOT = "willowpilot"
STORY = "willow-7"
ACK = "Selected the short summary."
PREFIX = "SCENE-ACTION: "
EXE_DIGEST = "2093d007b9c5b655149e1dfcb4e4c8884e55462ebb06dc68b2b5d25b69dade35"
RECONNECT_DIGEST = "e33ef1542890b6619fce16240d62d4e748f9e1a083c41dee5d2fbeb40a7931b5"


def check(ok, message):
    if not ok:
        raise RuntimeError(message)


def deck_text(title, question="Which note?", brief="Summarize", detail="Expand"):
    scene = dict(type="SCENE_SPAWN", storyline_id=STORY, title=title, windows=[
        dict(id="choices", component="action_deck", title=title, slot="bottom_strip",
             payload=dict(prompt=question, actions=[dict(id="short", label=brief), dict(id="long", label=detail)]))])
    return "```scene\n" + json.dumps(scene, separators=(",", ":")) + "\n```"


def verify_model(receipt, title):
    raw, usage = receipt["response"], receipt["usage"]
    check(len(raw) < 2048 and hashlib.sha256(raw.encode()).hexdigest() == receipt["digest"], "Model digest mismatch")
    check(0 < usage["prompt_tokens"] < 1664 and 0 < usage["completion_tokens"] < 384 and
          usage["total_tokens"] == usage["prompt_tokens"] + usage["completion_tokens"], "Invalid token counts")
    payload = json.loads(raw.split("\n")[1])["windows"][0]["payload"]
    question = payload["prompt"]
    brief, detail = [action["label"] for action in payload["actions"]]
    check(re.fullmatch(r"[A-Z][a-z]{1,8}(?: [A-Za-z][a-z]{0,8}){3,7}\?", question)
          and re.fullmatch(r"(?:Summarize|Condense|Shorten) [A-Za-z][a-z]{0,8}", brief)
          and re.fullmatch(r"(?:Expand|Explain|Elaborate) [A-Za-z][a-z]{0,8}", detail), "Unexpected model wording")
    check(raw == deck_text(title, question, brief, detail), "Unexpected scene structure or identity")
    return raw, usage, question, brief, detail


def read_model(root, title):
    return verify_model(json.loads((root / "model.json").read_text(encoding="utf-8")), title)


def test_model():
    title = "Willow 00000000"
    words = ("How should notes change?", "Condense notes", "Explain changes")
    raw = deck_text(title, *words)

    def receipt(text):
        return dict(response=text, digest=hashlib.sha256(text.encode()).hexdigest(),
                    usage=dict(prompt_tokens=101, completion_tokens=105, total_tokens=206))

    check(verify_model(receipt(raw), title)[2:] == words, "Model control failed")
    bad = [receipt(deck_text(title)), receipt(raw + "\nextra"), receipt(raw.replace(title, "Willow 11111111")),
           receipt(raw.replace('"short"', '"other"')), receipt(raw.replace(words[0], "Run a command!")),
           receipt(raw.replace(words[2], words[1])), dict(receipt(raw), digest="0" * 64), dict(receipt(raw), usage={})]
    for changed in bad:
        try:
            verify_model(changed, title)
        except (RuntimeError, KeyError, ValueError):
            continue
        raise RuntimeError("Invalid model output was accepted")
    print("Verified a model response fixture and rejected", len(bad), "invalid controls.")


def expected(event, brief="Summarize"):
    return dict(storyline_id=STORY, window="choices", action_id="short", label=brief,
                recipient=dict(agent=PILOT, event=event, node="", handle="@" + PILOT))


def verify(rows, chat, event, brief="Summarize"):
    check(all(r["conversation"] == chat and r["kind"] != "error" and not r.get("requests")
              for r in rows), "Unexpected chat, error or request")
    messages = [r for r in rows if r["kind"] == "message"]
    check([r["sender"] for r in messages] == ["human", PILOT, "human", PILOT], "Unexpected message sequence")
    _, source, answer, reply = messages
    check(source["id"] == event and source["seq"] < answer["seq"] < reply["seq"], "Wrong source event")
    check(answer["text"].startswith(PREFIX) and json.loads(answer["text"][len(PREFIX):]) == expected(event, brief),
          "Unexpected choice or recipient")
    check(answer["to"] == [PILOT] and reply["text"] == ACK, "Wrong target or acknowledgment")


def unanswered(rows, chat, original, calls, errors):
    check(calls == ["Summarize"] and not errors, "Unexpected provider request before re-presentation")
    check(all(r["conversation"] == chat and r["kind"] != "error" and not r.get("requests")
              for r in rows), "Unexpected chat, error or request while disconnected")
    messages = [r for r in rows if r["kind"] == "message"]
    check(messages == original and [r["sender"] for r in messages] == ["human", PILOT],
          "Changed source or premature scene reply")


def self_test():
    test_model()
    rows = [dict(kind="message", sender=sender, conversation="chat", seq=i, id=str(i))
            for i, sender in enumerate(["human", PILOT, "human", PILOT])]
    rows[2].update(text=PREFIX + json.dumps(expected("1")), to=[PILOT])
    rows[3]["text"] = ACK
    verify(rows, "chat", "1")
    cases = []
    for key in expected("1"):
        for field in (list(expected("1")[key]) if key == "recipient" else [None]):
            changed = expected("1")
            if field:
                changed[key][field] = "other"
            else:
                changed[key] = "other"
            trial = copy.deepcopy(rows)
            trial[2]["text"] = PREFIX + json.dumps(changed)
            cases.append(trial)
    for change in [dict(to=[]), dict(conversation="elsewhere"), dict(requests=["unexpected"])]:
        trial = copy.deepcopy(rows)
        trial[2].update(change)
        cases.append(trial)
    for case in cases + [rows + rows[2:], rows[:3]]:
        try:
            verify(case, "chat", "1")
        except RuntimeError:
            continue
        raise RuntimeError("A negative control passed")
    rows[2]["text"] = PREFIX + json.dumps(expected("1", "Condense notes"))
    verify(rows, "chat", "1", "Condense notes")
    try:
        verify(rows, "chat", "1")
    except RuntimeError:
        pass
    else:
        raise RuntimeError("The scripted label matched the model label")
    print("Verified both receipt formats and rejected", len(cases) + 3, "invalid receipts.")
    first = rows[:2]
    unanswered(first, "chat", first, ["Summarize"], [])
    rejected = [(rows[:3], ["Summarize"], []), (rows, ["Summarize", ACK], []),
                (first, ["Summarize", ACK], []), (first, ["Summarize"], ["rejected"]),
                ([first[0], dict(first[1], id="other")], ["Summarize"], []),
                (first + [dict(kind="error", conversation="chat")], ["Summarize"], [])]
    for data, calls, errors in rejected:
        try:
            unanswered(data, "chat", first, calls, errors)
        except RuntimeError:
            continue
        raise RuntimeError("Premature receipt accepted")
    print("Rejected", len(rejected), "changed sources or premature receipts.")


def hosted():
    check(sys.platform == "win32" and sys.prefix != sys.base_prefix and os.environ.get("GITHUB_ACTIONS") == "true"
          and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted" and os.environ.get("RUNNER_OS") == "Windows"
          and os.environ.get("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai"
          and Path(sys.prefix).resolve() == Path(os.environ["RUNNER_TEMP"], "hud-proof", "venv").resolve(),
          "Use the disposable Windows runner")
    check(importlib.metadata.version("aurelia-hud") == "0.7.4", "Unexpected installed HUD")


def owned(hwnd, pid):
    owner = ctypes.c_ulong()
    handle = ctypes.c_void_p(hwnd)
    api = ctypes.windll.user32
    api.GetWindowThreadProcessId(handle, ctypes.byref(owner))
    return owner.value == pid and api.IsWindowVisible(handle) and not api.IsIconic(handle)


def window(pid):
    found = []

    @ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)
    def visit(hwnd, data):
        if owned(hwnd, pid):
            title = ctypes.create_unicode_buffer(128)
            ctypes.windll.user32.GetWindowTextW(ctypes.c_void_p(hwnd), title, len(title))
            if title.value == "Consilium":
                found.append(hwnd)
        return 1

    ctypes.windll.user32.EnumWindows(visit, None)
    check(len(found) <= 1, "Ambiguous desktop")
    return found[0] if found else None


async def first_bus(root, deadline):
    # Use the wheel's ordinary SceneBus and --join so a visible deck can
    # outlive a normal bus shutdown. No synthetic socket or injected message.
    from aurelia.spatial.wire_bus import SceneBus
    bus = await SceneBus().start()
    try:
        (root / "listening").touch(exist_ok=False)
        while not (root / "disconnect").exists():
            if (root / "abort").exists() or time.monotonic() >= deadline:
                return
            await asyncio.sleep(.1)
        check(bus.hud_online, "HUD already disconnected")
    finally:
        await bus.stop()
    check(not (root / "hud" / "scene-bus.json").exists(), "Old discovery file remained")
    (root / "offline").touch(exist_ok=False)


def observe(root, title, live, retiring=False, replacement=False):
    # Start the unmodified wheel's normal storyline entry point. Observe its
    # actual native windows on the Qt thread and use a widget click, never a
    # substitute HUD socket, direct call to the bus or synthetic USER_ACTION.
    from PySide6.QtCore import QTimer, Qt, QMetaObject, QThread
    from PySide6.QtTest import QTest
    from PySide6.QtWidgets import QApplication
    from aurelia.spatial.__main__ import main
    from aurelia.spatial.widgets.action_deck import ActionDeckView
    from aurelia.spatial.widgets.base_frame import BaseFrame

    check(Path(os.environ["AURELIA_HOME"]).resolve() == root / "hud", "Wrong HUD profile")
    check(Path(sys.modules[main.__module__].__file__).resolve().is_relative_to(Path(sys.prefix).resolve()),
          "Expected the installed entry point")
    deadline = time.monotonic() + (220 if live else 125)
    state = {"clicked": False, "done": False, "failed": False}
    if retiring:
        bus = threading.Thread(target=lambda: asyncio.run(first_bus(root, deadline)), daemon=True)
        bus.start()
        while not (root / "listening").exists():
            check(bus.is_alive() and time.monotonic() < deadline, "Installed SceneBus failed to start")
            time.sleep(.05)

    def tick():
        app = QApplication.instance()
        try:
            check(QThread.currentThread() == app.thread() and app.platformName() == "windows", "Native Windows Qt required")
            check(time.monotonic() < deadline, "HUD deadline")
            if (root / "abort").exists():
                app.quit()
                return
            if not (root / "owner.json").exists():
                # On Windows the venv python.exe may start the base interpreter as a child.
                # Compare the bus PID with the actual Qt interpreter, and tie both to Popen.
                identity = json.loads((root / "hud" / "scene-bus.json").read_text(encoding="utf-8"))
                check(identity["pid"] == os.getpid(), "SceneBus is not owned by the Qt interpreter")
                staged = root / "owner.tmp"
                staged.write_text(json.dumps([os.getpid(), os.getppid()]), encoding="ascii")
                staged.rename(root / "owner.json")
                print("Verified discovery PID inside the native Qt process.")
            if state["clicked"]:
                if (root / ("retire" if retiring else "finish")).exists():
                    state["done"] = True
                    app.quit()
                    return
            else:
                frames = [w for w in app.topLevelWidgets() if isinstance(w, BaseFrame) and w.isVisible()]
                check(len(frames) <= 1, "Unexpected additional HUD frame")
                if frames:
                    frame = frames[0]
                    deck = frame.content
                    check(frame.provider == "consilium" and frame.window_id == "choices" and frame.spec.title == title
                          and isinstance(deck, ActionDeckView) and not deck.chosen, "Unexpected HUD content")
                    if (not frame.rolled and frame.windowHandle().isExposed() and deck.isVisible()
                            and deck.populate == 1 and set(deck.regions) == {"short", "long"}):
                        check(owned(int(frame.winId()), os.getpid()) and frame.screen().geometry().contains(frame.geometry().center()),
                              "HUD was not a visible Windows window")
                        question, brief, detail = (read_model(root, title)[2:] if live else
                                                   ("Which note?", "Summarize", "Expand"))
                        check(deck.data.prompt == question and
                              [(a.id, a.label) for a in deck.data.actions] == [("short", brief), ("long", detail)],
                              "The rendered question or actions differ from the source")
                        if retiring and not (root / "try-old").is_file():
                            (root / "old-deck").touch()
                            QTimer.singleShot(150, tick)
                            return
                        if replacement:
                            check((root / "present").is_file(), "Old scene replayed before Show in Aurelia")
                        image = deck.grab().toImage()
                        colors = {image.pixel(x, y) for x in range(0, image.width(), 3) for y in range(0, image.height(), 3)}
                        check(not image.isNull() and len(colors) > 8, "Blank rendering")
                        spot = deck.regions["long" if retiring else "short"].center().toPoint()
                        check(deck.rect().contains(spot), "Choice outside the rendered deck")
                        print("Visible native Windows Aurelia 0.7.4 action deck from Consilium,",
                              image.width(), "x", image.height(), "sampled colors", len(colors))
                        if retiring:
                            check((root / "offline").is_file() and not (root / "hud" / "scene-bus.json").exists(),
                                  "Old scene still has a bus")
                            QTest.mouseClick(deck, Qt.MouseButton.LeftButton, pos=spot)
                            check(deck.chosen == "long", "Offline click did not reach the old deck")
                            state["clicked"] = True
                            (root / "tried-old").touch(exist_ok=False)
                            print("Selected Expand on the disconnected native deck.")
                            QTimer.singleShot(150, tick)
                            return
                        QTest.mouseClick(deck, Qt.MouseButton.LeftButton, pos=spot)
                        check(deck.chosen == "short", "Click not received")
                        QTest.mouseClick(deck, Qt.MouseButton.LeftButton, pos=deck.regions["long"].center().toPoint())
                        check(deck.chosen == "short", "Second click changed the answer")
                        state["clicked"] = True
                        print("Selected the first option. Second click left the original choice in place.")
            QTimer.singleShot(150, tick)
        except BaseException as error:
            state["failed"] = True
            print("HUD observation failed:", type(error).__name__, str(error) if isinstance(error, RuntimeError) else "")
            app.quit()

    def start():
        while time.monotonic() < deadline:
            app = QApplication.instance()
            if app and (root / "hud" / "scene-bus.json").exists():
                try:
                    QTimer.singleShot(0, app, tick)
                    print("Installed scene bus and Qt application started.")
                    return
                except Exception as error:
                    print("Cannot schedule native observation:", type(error).__name__)
                    break
            time.sleep(.1)
        if QApplication.instance():
            QMetaObject.invokeMethod(QApplication.instance(), "quit", Qt.ConnectionType.QueuedConnection)

    threading.Thread(target=start, daemon=True).start()
    options = ["--mute", "--no-journal", "--no-motion", "--no-updates", "--brain", "none", "--listen", "off"]
    code = main(options + (["--join"] if retiring else []))
    if retiring:
        bus.join(timeout=3)
        check(not bus.is_alive() and (root / "offline").exists(), "Incomplete bus shutdown")
    check(code == 0 and state["done"] and not state["failed"], "Incomplete native HUD trial")


def provider(marker, supply, calls, errors):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def send_json(self, value):
            data = json.dumps(value).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            if self.path == "/v1/models" and self.headers.get("Authorization") == "Bearer " + marker:
                self.send_json(dict(data=[dict(id=PILOT)]))
            else:
                self.send_error(404)

        def do_POST(self):
            try:
                self.connection.settimeout(5)
                size = int(self.headers.get("Content-Length", 0))
                check(self.path == "/v1/chat/completions" and self.headers.get("Authorization") == "Bearer " + marker
                      and 0 < size < 1000000, "Unexpected local request")
                request = json.loads(self.rfile.read(size))
                check(request["model"] == PILOT and len(calls) < 2, "Unexpected provider call")
                prompt = request["messages"][-1]["content"]
                if not calls:
                    reply, usage, brief = supply(prompt)
                    calls.append(brief)
                else:
                    check(PREFIX in prompt and calls[0] in prompt, "Choice missing in provider prompt")
                    reply, usage = ACK, None
                    calls.append(ACK)
                response = dict(choices=[dict(message=dict(role="assistant", content=reply))])
                if usage:
                    response["usage"] = usage
                self.send_json(response)
            except Exception as error:
                errors.append(type(error).__name__)
                self.send_error(400)
    return ThreadingHTTPServer(("127.0.0.1", 0), Handler)


def scene_button(root, env, pid, hwnd, phase):
    powershell = Path(env["SYSTEMROOT"], "System32", "WindowsPowerShell", "v1.0", "powershell.exe")
    driver = Path(__file__).with_name("windows-aurelia-reconnect.ps1").resolve()
    subprocess.run([str(powershell), "-STA", "-NoProfile", "-NonInteractive", "-File", str(driver),
                    "-AppId", str(pid), "-Window", str(hwnd), "-Phase", phase],
                   cwd=root, env=env, check=True, timeout=40)


def trial(root, live, reconnect=False):
    exe = Path(os.environ["LOCALAPPDATA"], "Consilium", "consilium.exe")
    version, digest = ("0.6.27", RECONNECT_DIGEST) if reconnect else ("0.6.26", EXE_DIGEST)
    check(hashlib.sha256(exe.read_bytes()).hexdigest() == digest, "Wrong installed Consilium")
    print("Verified installed Consilium", version, "executable SHA256", digest)
    with socket.socket() as sock:
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
        sock.bind(("127.0.0.1", 8765))
    profile, project, data = root / "profile", root / "project", root / "hud"
    for folder in [profile, project, data]:
        folder.mkdir()
    title = "Willow " + uuid.uuid4().hex[:8]
    question = "Show the Willow choices"
    if live:
        question += (" in a scene titled " + title + ". Write a short question about editing release notes. "
                     "Name two actions in your own words, one for a summary and one for more detail.")

    def supply(prompt):
        check(question in prompt, "Unexpected prompt")
        if not live:
            return deck_text(title), None, "Summarize"
        # Send the exact synthetic user request to Qwen, excluding private
        # runtime context. Generate once, after the installed CLI requests it.
        start = prompt.index(question)
        driver = Path(__file__).with_name("windows-aurelia-model.mjs").resolve()
        subprocess.run(["node", str(driver), title], input=prompt[start:start + len(question)],
                       text=True, encoding="utf-8", cwd=root, env=env, check=True, timeout=75)
        raw, usage, _, brief, _ = read_model(root, title)
        return raw, usage, brief

    marker = uuid.uuid4().hex
    calls, errors = [], []
    env = {k: v for k, v in os.environ.items() if k.upper() in {
        "PATH", "PATHEXT", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "PROGRAMDATA", "PROGRAMFILES", "PROGRAMFILES(X86)",
        "COMSPEC", "TEMP", "TMP", "SYSTEMROOT", "WINDIR", "RUNNER_OS", "RUNNER_TEMP", "RUNNER_ENVIRONMENT",
        "GITHUB_ACTIONS", "GITHUB_REPOSITORY", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE"}}
    env.update(CONSILIUM_DATA=str(profile), CONSILIUM_SKILLS_DIR=str(profile / "skills"), AURELIA_HOME=str(data),
               WEBVIEW2_USER_DATA_FOLDER=str(root / "webview"), NO_PROXY="127.0.0.1,localhost")
    if reconnect:
        env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = "--force-renderer-accessibility"
    server = provider(marker, supply, calls, errors)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    files = {
        "custom-ais.json": [dict(id=PILOT, name="Willow Pilot", model=PILOT, local=False,
                                 base_url="http://127.0.0.1:%d/v1" % server.server_address[1])],
        "api-keys.json": {PILOT: dict(key=marker)},
        "council.json": dict(members=[PILOT], default_access="chat", live_replies=False, auto_continue=False,
                             auto_run_commands=False, auto_local_backup=False, auto_install_updates=False,
                             auto_update_agent_clis=False, auto_update_switchblade=False, super_harness=False),
    }
    for name, value in files.items():
        (profile / name).write_text(json.dumps(value), encoding="utf-8")
    (profile / "last-version.txt").write_text(version, encoding="utf-8")
    app = hud = None

    def wait(label, get, seconds):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            check(not errors, "Local provider rejected a request during " + label)
            check(hud.poll() is None and (app is None or app.poll() is None), "Unexpected exit during " + label)
            result = get()
            if result:
                return result
            time.sleep(.25)
        raise RuntimeError("Timed out waiting for " + label)

    def start_hud(observer):
        nonlocal hud
        hud = subprocess.Popen([sys.executable, "-I", "-u", __file__, observer, title], cwd=root, env=env)
        wait("HUD discovery", lambda: (root / "owner.json").is_file(), 35)
        pid, parent = json.loads((root / "owner.json").read_text(encoding="ascii"))
        check(hud.pid in (pid, parent), "HUD process is unrelated to the started interpreter")
        print("Interpreter via venv launcher:", hud.pid != pid)
        discovery = json.loads((data / "scene-bus.json").read_text(encoding="utf-8"))
        check(discovery["url"] == "ws://127.0.0.1:8765" and discovery["protocol"] == "aurelia.scene/1"
              and discovery["pid"] == pid
              and isinstance(discovery.get("token"), str) and discovery["token"],
              "Unexpected bus endpoint")
        return discovery["token"]

    try:
        original_bus = start_hud("--hud-retire" if reconnect else "--hud-live" if live else "--hud")
        subprocess.run([str(exe), "ask", question, "--new", "--folder", str(project)],
                       cwd=root, env=env, check=True, timeout=95 if live else 35, stdout=subprocess.DEVNULL)
        [journal] = (profile / "conversations").glob("*.jsonl")

        def rows():
            return [json.loads(line) for line in journal.read_text(encoding="utf-8").splitlines() if line.strip()]

        [origin] = [r for r in rows() if r["sender"] == PILOT and r["kind"] == "message"]
        if live:
            text, _, _, brief, _ = read_model(root, title)
        else:
            text, brief = deck_text(title), "Summarize"
        check(origin["text"] == text and calls == [brief], "Scene missing in the original conversation")
        print("Verified the exact", "Qwen-generated" if live else "scripted", "scene in the installed CLI journal.")
        app = subprocess.Popen([str(exe)], cwd=root, env=env, stdout=subprocess.DEVNULL)
        hwnd = wait("visible installed Consilium window", lambda: window(app.pid), 40)
        print("Verified the Consilium window on this desktop.")
        if reconnect:
            original = [r for r in rows() if r["kind"] == "message"]

            def check_quiet():
                check(owned(hwnd, app.pid) and app.poll() is None, "Original window was lost")
                unanswered(rows(), journal.stem, original, calls, errors)

            wait("first rendered action deck", lambda: (root / "old-deck").is_file(), 55)
            check_quiet()
            (root / "disconnect").touch(exist_ok=False)
            wait("first bus shutdown", lambda: (root / "offline").is_file(), 20)
            check(not (data / "scene-bus.json").exists(), "Old bus discovery remained")
            scene_button(root, env, app.pid, hwnd, "Offline")
            (root / "try-old").touch(exist_ok=False)
            wait("offline Expand click", lambda: (root / "tried-old").is_file(), 10)
            time.sleep(2)
            check_quiet()
            (root / "retire").touch(exist_ok=False)
            check(hud.wait(timeout=15) == 0, "Abnormal first HUD shutdown")
            (root / "owner.json").unlink()
            check_quiet()
            print("Disconnected Expand produced zero actions, replies or follow-up requests.")
            started = time.monotonic()
            check(start_hud("--hud-replace") != original_bus, "Bus token was reused")
            scene_button(root, env, app.pid, hwnd, "Ready")
            check_quiet()
            print("Verified fresh bus token and automatic rediscovery within",
                  round(time.monotonic() - started, 2), "seconds of restarting the HUD.")
            (root / "present").touch(exist_ok=False)
            scene_button(root, env, app.pid, hwnd, "Show")
        wait("reply at the original provider", lambda: any(r.get("text") == ACK for r in rows()), 55)
        time.sleep(2)
        verify(rows(), journal.stem, origin["id"], brief)
        check(calls == [brief, ACK] and not errors and owned(hwnd, app.pid), "Duplicate follow-up or wrong window")
        check(ctypes.windll.user32.PostMessageW(ctypes.c_void_p(hwnd), 0x0010, 0, 0), "Could not request close")
        check(app.wait(timeout=20) == 0, "Abnormal Consilium shutdown")
        (root / "finish").touch(exist_ok=False)
        check(hud.wait(timeout=15) == 0 and not (data / "scene-bus.json").exists(), "Abnormal HUD shutdown")
        verify(rows(), journal.stem, origin["id"], brief)
        check(calls == [brief, ACK] and not errors and not list(project.iterdir()), "Unexpected requests or project writes")
        if reconnect:
            check([r for r in rows() if r["kind"] == "message"][:2] == original, "Original messages changed")
        check(hashlib.sha256(exe.read_bytes()).hexdigest() == digest, "Installed app changed")
        print("Verified exactly one SCENE-ACTION to the source author, event and conversation, one scripted reply,",
              "unchanged executable, empty project and normal exits.")
    finally:
        server.shutdown()
        server.server_close()
        if hud and hud.poll() is None:
            (root / "abort").touch()
            try:
                hud.wait(timeout=6)
            except subprocess.TimeoutExpired:
                pass
        for process in (app, hud):
            if process and process.poll() is None:
                process.terminate()
                process.wait(timeout=10)


if __name__ == "__main__":
    if sys.argv[1:] == ["--self-test"]:
        self_test()
    else:
        hosted()
        if len(sys.argv) == 3 and sys.argv[1] in ("--hud", "--hud-live", "--hud-retire", "--hud-replace"):
            observe(Path.cwd().resolve(), sys.argv[2], sys.argv[1] == "--hud-live",
                    retiring=sys.argv[1] == "--hud-retire", replacement=sys.argv[1] == "--hud-replace")
        else:
            check(sys.argv[1:] in ([], ["--live"], ["--reconnect"]), "Unexpected trial arguments")
            with tempfile.TemporaryDirectory(prefix="willow-hud-", dir=os.environ["RUNNER_TEMP"],
                                             ignore_cleanup_errors=True) as directory:
                trial(Path(directory).resolve(), sys.argv[1:] == ["--live"], sys.argv[1:] == ["--reconnect"])
