"""One inert synthetic card per disposable linked desktop and native HUD process."""
import json
from pathlib import Path


DATA = {
    "chart": dict(kind="line", unit="ms", series=[dict(name="Sample", points=[[1, 20], [2, 24], [3, 19]])]),
    "table": dict(columns=["Stage", "Count"], rows=[["Plan", 1], ["Review", 3]]),
    "stats": dict(items=[dict(label="Complete", value=3, percent=75), dict(label="Waiting", value=1)]),
    "steps": dict(steps=[dict(id="one", title="Prepare", state="done"),
                        dict(id="two", title="Review", state="doing")]),
    "kanban": dict(columns=[dict(id="next", title="Next", cards=[dict(id="note", title="Review labels")]),
                            dict(id="done", title="Done", cards=[])]),
    "tree": dict(nodes=[dict(id="root", label="Sample"), dict(id="leaf", parent="root", label="Labels")]),
    "matrix": dict(columns=["A", "B"], rows=[dict(label="Sample", cells=[dict(state="pass", text="OK"),
                                                                       dict(state="fail", text="Check")])]),
    "timeline": dict(items=[dict(id="plan", label="Plan", start="2027-01-01", end="2027-01-04", status="running"),
                            dict(id="done", label="Done", start="2027-01-08", milestone=True)]),
    "map": dict(latitude=27.8, longitude=-81.7, zoom=6, label="Sample location"),
    "form": dict(fields=[dict(id="caption", label="Caption", kind="text", required=True)]),
    "diff": dict(subject="Sample labels", changes=[dict(id="one", heading="First", before="Red", after="Blue"),
                                                   dict(id="two", heading="Second", before="Gray", after="Green")]),
    "approval": dict(action="Use blue labels in the sample preview", risk="low"),
}
ACTIONS = {
    "form": ("submit", dict(values=dict(caption="Blue labels"))),
    "diff": ("apply_changes", dict(accepted=["one"], rejected=["two"])),
    "approval": ("reject", {}),
}
MODES = {"card-" + kind for kind in DATA}


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def contains(actual, expected):
    """Permit schema defaults but require every fixture field and the exact order and size of lists."""
    if isinstance(expected, dict):
        return isinstance(actual, dict) and all(k in actual and contains(actual[k], v) for k, v in expected.items())
    if isinstance(expected, list):
        return (isinstance(actual, list) and len(actual) == len(expected)
                and all(contains(a, b) for a, b in zip(actual, expected)))
    return actual == expected and isinstance(actual, bool) == isinstance(expected, bool)


class Case:
    def __init__(self, mode):
        require(mode in MODES, "Unexpected HUD trial")
        self.mode = mode
        self.kind = kind = mode.removeprefix("card-")
        self.component = {"timeline": "schedule", "map": "map_pin"}.get(kind, kind)
        self.title = "Orchid " + kind
        self.ask = "LH7-OWNER. Show the sample " + kind + " card. No tools."
        self.id = "orchid-" + kind
        self.ack = "Received the sample " + kind + " response." if kind in ACTIONS else None
        value = dict(widget_id=self.id, version=1, type=kind, title=self.title, source_run_id="orchid-7",
                     lifecycle_state="ready", data=DATA[kind])
        self.card = "```widget\n" + json.dumps(value, separators=(",", ":")) + "\n```"
        self.expected = DATA[kind]
        if kind == "map":
            self.expected = dict(pins=[dict(id="place", label="Sample location", lat=27.8, lon=-81.7)])

    def reply(self, turn, prompt):
        if turn == 0:
            require(self.ask in prompt and self.id not in prompt, "Wrong initial card prompt")
            return self.card
        require(turn == 1 and self.ack and "WIDGET-ACTION:" in prompt and self.id in prompt
                and ACTIONS[self.kind][0] in prompt, "Unexpected provider turn")
        return self.ack

    def answer(self):
        name, payload = ACTIONS[self.kind]
        return dict(widget_id=self.id, version=1, action=name, payload=payload)

    def inspect(self, frame, root):
        view = frame.content
        require((root / "present").is_file() and frame.provider == "consilium" and frame.window_id == self.id
                and frame.spec.version == 1 and frame.spec.title == self.title
                and frame.spec.component == self.component, "Wrong linked HUD window")
        if frame.rolled or not frame.windowHandle().isExposed() or not view.isVisible() or view.populate != 1:
            return False
        module = "aurelia.spatial.widgets." + self.component
        require(type(view).__module__ == module and frame.screen().geometry().contains(frame.geometry().center())
                and view.data == frame.spec.data() and contains(view.data.model_dump(mode="json"), self.expected),
                "Wrong native card view or payload")
        image = view.grab().toImage()
        colors = {image.pixel(x, y) for x in range(0, image.width(), 3) for y in range(0, image.height(), 3)}
        require(not image.isNull() and len(colors) > 8, "Blank native card")
        print("Exposed X11", self.kind, "as", self.component, image.width(), "x", image.height(),
              "sampled colors", len(colors))
        if self.ack:
            self.respond(view)
        (root / "observed").touch(exist_ok=False)
        return True

    def respond(self, view):
        from PySide6.QtCore import Qt
        from PySide6.QtTest import QTest

        def click(rect):
            spot = rect.center().toPoint()
            require(view.rect().contains(spot), "Control outside the visible card")
            QTest.mouseClick(view, Qt.MouseButton.LeftButton, pos=spot)

        if self.kind == "form":
            editor = view.editors["caption"]
            require(editor.isVisible() and not editor.visibleRegion().isEmpty() and editor.isEnabled()
                    and not editor.text(), "Expected a visible empty input")
            click(view.send)
            require(view.done is None and view.missing(), "Incomplete form accepted")
            QTest.mouseClick(editor, Qt.MouseButton.LeftButton)
            QTest.keyClicks(editor, "Blue labels")
            require(view.values() == ACTIONS["form"][1]["values"] and not view.missing(), "Wrong form entry")
            click(view.send)
            require(view.done == "sent" and not editor.isEnabled(), "Form did not lock after submission")
            click(view.send)
        elif self.kind == "diff":
            require(view.asks and not view.choices and view.done is None, "Wrong review state")
            for key, choice in (("one", "accept"), ("two", "reject")):
                rect = view.toggles[key, choice].translated(view.view.left(), view.view.top() - view.scroll)
                require(view.view.contains(rect.center()), "Change toggle was clipped")
                click(rect)
                require(view.choices.get(key) == choice, "Wrong review selection")
                click(view.buttons["send"])
                require(view.done == (None if key == "one" else "sent"), "Wrong review send state")
            click(view.buttons["send"])
        elif self.kind == "approval":
            require(view.chosen is None and not view.data.command, "Expected an inert undecided proposal")
            click(view.buttons["reject"])
            require(view.chosen == "reject", "Rejection failed")
            click(view.buttons["reject"])
        else:
            raise RuntimeError("Display-only card cannot send a reply")


if __name__ == "__main__":
    # The isolated interpreter omits the checkout from its import path. Load
    # only the sibling observer, leaving all Aurelia imports in the installed wheel.
    from runpy import run_path
    observe = run_path(str(Path(__file__).resolve().with_name("linked_poll.py")))["observe"]
    observe(Case(Path.cwd().name))
