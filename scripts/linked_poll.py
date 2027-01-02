"""Installed Linux Aurelia card observer and read-only PeerLink journal checks."""
import importlib.metadata
import json
import os
from pathlib import Path
import socket
import sys
import threading
import time
import uuid


PILOT = "orchid"
SOURCE = "LH7-OWNER. Ask for the report choices with a poll. No tools."
TITLE = "Orchid report"
POLL = "orchid-report"
ACK = "Recorded notes and checks."
PREFIX = "WIDGET-ACTION: "
QUESTIONS = {
    1: ("Which format?", [("brief", "Summary"), ("full", "Full report")]),
    2: ("Which sections?", [("notes", "Notes"), ("cost", "Cost"), ("checks", "Checks")]),
}


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def mirror_catalog(port):
    # link::known_ais intersects the peer roll call with this profile's catalogue.
    # A keyless, nonmember namesake allows the remote ID without a local fallback.
    return [dict(id=PILOT, name="Orchid catalog", model=PILOT, local=False,
                 base_url="http://127.0.0.1:%d/mirror-catalog" % port)]


def check_catalog(folder, port):
    catalog = folder / "custom-ais.json"
    keys = folder / "api-keys.json"
    require(catalog.is_file() and json.loads(catalog.read_text()) == mirror_catalog(port),
            "Expected only the catalog entry for the linked pilot")
    require(not keys.exists() or json.loads(keys.read_text()) == {}, "Unexpected mirror key")
    require(json.loads((folder / "council.json").read_text())["members"] == [], "Unexpected mirror member")


def card(version):
    question, choices = QUESTIONS[version]
    data = dict(question=question, multiple=version == 2, options=[dict(id=k, label=v) for k, v in choices])
    value = dict(widget_id=POLL, version=version, type="poll", title=TITLE,
                 source_run_id="orchid-7", lifecycle_state="ready", data=data)
    return "```widget\n" + json.dumps(value, separators=(",", ":")) + "\n```"


def recipient(event):
    return dict(agent=PILOT, node="node-blue", event=event, handle="@" + PILOT + "-blue")


def vote(version, event):
    return dict(widget_id=POLL, version=version, action="vote",
                payload=dict(options=["brief"] if version == 1 else ["notes", "checks"]),
                recipient=recipient(event))


def reply(turn, prompt):
    if turn == 0:
        require(SOURCE in prompt and POLL not in prompt, "Unexpected poll request")
        return card(1)
    require(turn in (1, 2) and PREFIX in prompt and POLL in prompt
            and all(key in prompt for key in vote(turn, "")["payload"]["options"]), "Missing linked vote")
    return card(2) if turn == 1 else ACK


def messages(rows, chat, finished, case=None):
    require(str(uuid.UUID(chat)) == chat, "Invalid trial conversation")
    selected = []
    for event in rows:
        require(not any(event.get(k) for k in ("harness", "attachments", "signal_group", "requests")),
                "Unexpected work in a HUD journal")
        if event["kind"] == "system":
            require(event["sender"] == "consilium" and PREFIX not in event["text"] and POLL not in event["text"]
                    and (not case or case.id not in event["text"]),
                    "Unexpected system message")
            continue
        require(event["conversation"] == chat, "Unexpected conversation")
        if event["kind"] == "seen":
            require(event["sender"] == PILOT and not event["text"], "Unexpected read receipt")
            continue
        require(event["kind"] == "message" and str(uuid.UUID(event["id"])) == event["id"], "Unexpected event")
        selected.append(event)
    replies = [case.card] if case else [card(1)]
    if finished:
        if not case:
            replies.extend([card(2), ACK])
        elif case.ack:
            replies.append(case.ack)
    require([e["sender"] for e in selected] == ["human", PILOT] * len(replies)
            and all(a["seq"] < b["seq"] for a, b in zip(selected, selected[1:])), "Wrong turn count or order")
    require(selected[0]["text"] == (case.ask if case else SOURCE)
            and [e["text"] for e in selected[1::2]] == replies, "Changed source or reply")
    return selected


def check(owner, mirror, owner_id, mirror_id, *, finished, case=None):
    left = messages(owner, owner_id, finished, case)
    right = messages(mirror, mirror_id, finished, case)
    require(owner_id != mirror_id and len({e["id"] for e in left + right}) == len(left + right),
            "Expected distinct chats and event identities")
    require(left[0]["to"] == [PILOT], "Wrong original pilot")
    for i, (home, copy) in enumerate(zip(left, right)):
        require(home["text"] == copy["text"], "Different contents across the link")
        if i in (2, 4):
            origin, imported, peer = copy, home, "amber"
            require(copy["to"] == [] and home["to"] == [PILOT] and not home.get("trigger") and not copy.get("trigger"),
                    "Wrong native reply route")
            line = copy["text"]
            event = left[i - 1]["id"]
            expected = dict(case.answer(), recipient=recipient(event)) if case else vote(i // 2, event)
            require(line.startswith(PREFIX) and json.loads(line[len(PREFIX):]) == expected,
                    "Wrong action, recipient or original author event")
        else:
            origin, imported, peer = home, copy, "blue"
        require(origin.get("via") is None and origin.get("source_event") is None and imported.get("via") == peer
                and imported.get("source_event") == "ev:node-" + peer + "/" + origin["id"], "Wrong linked origin")
        if i % 2:
            original = right[0]["source_event"] if i == 1 else left[i - 1]["source_event"]
            require(home.get("trigger") == left[i - 1]["id"]
                    and copy.get("trigger") in (right[i - 1]["id"], original),
                    "Wrong answer trigger")
    return left, right


def observe(case=None):
    """Run the wheel's normal entry point and click the native controls on the Qt thread."""
    root = Path.cwd()
    require(os.geteuid() != 0 and [n for _, n in socket.if_nameindex()] == ["lo"]
            and root.name == (case.mode if case else "poll") and root.parent.name.startswith("linked-harness-")
            and Path(os.environ["AURELIA_HOME"]) == root / "hud"
            and Path(sys.prefix) == root.parent / "venv" and sys.prefix != sys.base_prefix
            and importlib.metadata.version("aurelia-hud") == "0.7.4", "Isolated installed HUD required")
    from PySide6.QtCore import QTimer, QThread, Qt
    from PySide6.QtTest import QTest
    from PySide6.QtWidgets import QApplication
    from aurelia.spatial.__main__ import main
    from aurelia.spatial.widgets.base_frame import BaseFrame
    from aurelia.spatial.widgets.poll import PollView

    require(Path(sys.modules[main.__module__].__file__).resolve().is_relative_to(Path(sys.prefix).resolve()),
            "Wrong HUD entry point")
    deadline = time.monotonic() + 170
    shown = []
    complete = False

    def answer(frame):
        view, version = frame.content, frame.spec.version
        require((root / "present").exists() and frame.provider == "consilium" and frame.window_id == POLL
                and frame.spec.title == TITLE and isinstance(view, PollView), "Unexpected HUD card")
        if shown:
            previous, widget, handle = shown[-1]
            require(frame is previous and view is widget and int(frame.winId()) == handle, "Poll window changed")
            if version == len(shown):
                return
        require(version == len(shown) + 1 and version in QUESTIONS, "Unexpected HUD version")
        question, choices = QUESTIONS[version]
        if (frame.rolled or not frame.windowHandle().isExposed() or not view.isVisible()
                or view.populate != 1 or set(view.regions) != {key for key, _ in choices}):
            return
        require(frame.screen().geometry().contains(frame.geometry().center()) and view.data.question == question
                and [(a.id, a.label) for a in view.data.options] == choices and view.data.multiple == (version == 2)
                and not view.picked and view.done is None, "Wrong question, choices or stale selection")
        image = view.grab().toImage()
        colors = {image.pixel(x, y) for x in range(0, image.width(), 3) for y in range(0, image.height(), 3)}
        require(not image.isNull() and len(colors) > 8, "Blank poll view")
        print("Exposed X11 poll", version, image.width(), "x", image.height(), "sampled colors", len(colors))

        def click(key):
            spot = (view.send if key == "send" else view.regions[key]).center()
            require(view.rect().contains(spot.toPoint()) and (key == "send" or view.view.contains(spot)),
                    "Control outside the visible poll")
            QTest.mouseClick(view, Qt.MouseButton.LeftButton, pos=spot.toPoint())

        click("send")
        require(not view.picked and view.done is None, "Empty submission accepted")
        picked = ["brief"] if version == 1 else ["checks", "notes"]
        for key in picked:
            click(key)
        require(view.picked == picked and view.done is None, "Selection failed")
        click("send")
        require(view.done == "sent", "Vote not sent")
        click("full" if version == 1 else "cost")
        click("send")
        require(view.picked == picked and view.done == "sent", "Duplicate changed the poll")
        shown.append((frame, view, int(frame.winId())))
        if version == 2:
            (root / "voted").touch(exist_ok=False)
            print("Same window and view, selection reset, second vote selected in reverse order.")

    def tick():
        nonlocal complete
        app = QApplication.instance()
        try:
            require(app.platformName() == "xcb" and app.thread() == QThread.currentThread(), "Native X11 required")
            require(time.monotonic() < deadline, "HUD deadline")
            frames = [w for w in app.topLevelWidgets() if isinstance(w, BaseFrame) and w.isVisible()]
            require(len(frames) <= 1, "Extra HUD frame")
            if frames and case:
                if shown:
                    require(frames[0] is shown[0], "Card window changed")
                elif case.inspect(frames[0], root):
                    shown.append(frames[0])
            elif frames:
                answer(frames[0])
            if (root / "finish").exists():
                complete = len(shown) == (1 if case else 2)
                app.quit()
            else:
                QTimer.singleShot(100, tick)
        except Exception as error:
            print("HUD check failed", str(error) if isinstance(error, RuntimeError) else type(error).__name__)
            app.quit()

    def start():
        while time.monotonic() < deadline:
            app = QApplication.instance()
            if app and (root / "hud" / "scene-bus.json").exists():
                QTimer.singleShot(0, app, tick)
                return
            time.sleep(.1)

    threading.Thread(target=start, daemon=True).start()
    code = main(["--mute", "--no-journal", "--no-motion", "--no-updates", "--brain", "none", "--listen", "off"])
    require(code == 0 and complete, "Incomplete native HUD observation")


if __name__ == "__main__":
    observe()
