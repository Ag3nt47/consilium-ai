"""Reject misdirected, replayed or extra HUD replies even if the other journal looks right."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from uuid import uuid4

import linked_poll as poll


def identifier():
    return str(uuid4())


def histories():
    left, right = [], []
    owner, mirror = identifier(), identifier()
    for i, text in enumerate([poll.SOURCE, poll.card(1), None, poll.card(2), None, poll.ACK]):
        replying = i in (2, 4)
        home, copy = identifier(), identifier()
        if replying:
            text = poll.PREFIX + json.dumps(poll.vote(i // 2, left[i - 1]["id"]))
        common = dict(sender="human" if i % 2 == 0 else poll.PILOT, kind="message", seq=i + 1, text=text)
        a = dict(common, id=home, conversation=owner, to=[poll.PILOT] if i % 2 == 0 else [])
        b = dict(common, id=copy, conversation=mirror, to=[])
        if replying:
            a.update(via="amber", source_event="ev:node-amber/" + copy)
        else:
            b.update(via="blue", source_event="ev:node-blue/" + home)
        if i % 2:
            a["trigger"], b["trigger"] = left[-1]["id"], right[-1]["id"]
        left.append(a)
        right.append(b)
    return left, right, owner, mirror


class LinkedPoll(unittest.TestCase):
    def test_mirror_catalog_recognizes_only_the_keyless_nonmember(self):
        with TemporaryDirectory() as name:
            root = Path(name)
            catalog = root / "custom-ais.json"
            council = root / "council.json"
            keys = root / "api-keys.json"
            council.write_text(json.dumps(dict(members=[])))
            with self.assertRaises(RuntimeError):
                poll.check_catalog(root, 7123)
            catalog.write_text(json.dumps(poll.mirror_catalog(7123)))
            poll.check_catalog(root, 7123)
            for field, value in [("id", "other"), ("local", True), ("base_url", "http://127.0.0.1:7123/v1")]:
                entry = poll.mirror_catalog(7123)
                entry[0][field] = value
                catalog.write_text(json.dumps(entry))
                with self.assertRaises(RuntimeError):
                    poll.check_catalog(root, 7123)
            catalog.write_text(json.dumps(poll.mirror_catalog(7123)))
            keys.write_text(json.dumps({poll.PILOT: {}}))
            with self.assertRaises(RuntimeError):
                poll.check_catalog(root, 7123)
            keys.write_text("{}")
            council.write_text(json.dumps(dict(members=[poll.PILOT])))
            with self.assertRaises(RuntimeError):
                poll.check_catalog(root, 7123)

    def test_complete_and_incomplete_turns(self):
        left, right, owner, mirror = histories()
        right[1]["trigger"] = right[0]["source_event"]
        poll.check(left[:2], right[:2], owner, mirror, finished=False)
        poll.check(left, right, owner, mirror, finished=True)
        for side in (0, 1):
            for n in (1, 2, 3, 4, 5, 7):
                pair = [left, right]
                pair[side] = pair[side][:n] + (pair[side][-1:] if n == 7 else [])
                with self.assertRaises(RuntimeError):
                    poll.check(*pair, owner, mirror, finished=True)

    def test_both_copies_cannot_agree_on_a_wrong_route(self):
        for bad in ("linked-event", "local-handle", "local-node", "other-agent", "old-event", "wrong-version",
                    "approval", "other-widget", "reverse-order", "empty"):
            with self.subTest(bad=bad):
                left, right, owner, mirror = histories()
                action = poll.vote(2, left[3]["id"])
                route = action["recipient"]
                if bad == "linked-event":
                    route["event"] = right[3]["id"]
                elif bad == "local-handle":
                    route["handle"] = "@" + poll.PILOT
                elif bad == "local-node":
                    route["node"] = ""
                elif bad == "other-agent":
                    route["agent"] = "other"
                elif bad == "old-event":
                    route["event"] = left[1]["id"]
                elif bad == "wrong-version":
                    action["version"] = 1
                elif bad == "approval":
                    action["action"] = "approve_once"
                elif bad == "other-widget":
                    action["widget_id"] = "other"
                elif bad == "reverse-order":
                    action["payload"]["options"].reverse()
                else:
                    action["payload"]["options"] = []
                left[4]["text"] = right[4]["text"] = poll.PREFIX + json.dumps(action)
                with self.assertRaises(RuntimeError):
                    poll.check(left, right, owner, mirror, finished=True)

    def test_reject_misfiled_replies_and_side_effects(self):
        for side, position, changes in (
            (0, 2, {"via": "blue"}), (1, 3, {"source_event": "ev:node-amber/elsewhere"}),
            (0, 5, {"trigger": identifier()}), (1, 5, {"trigger": None}), (1, 1, {"conversation": identifier()}),
            (0, 4, {"to": []}), (1, 4, {"to": [poll.PILOT]}), (0, 4, {"requests": ["unexpected"]}),
            (1, 0, {"attachments": ["extra"]}), (0, 1, {"text": poll.card(2)}), (0, 3, {"seq": 1}),
            (1, 2, {"source_event": "ev:node-blue/other"}), (1, 2, {"text": "different"}),
        ):
            data = histories()
            data[side][position].update(changes)
            with self.assertRaises(RuntimeError):
                poll.check(*data, finished=True)

    def test_scripted_turns_require_votes(self):
        self.assertEqual(poll.reply(0, poll.SOURCE), poll.card(1))
        for version, expected in [(1, poll.card(2)), (2, poll.ACK)]:
            line = poll.PREFIX + json.dumps(poll.vote(version, identifier()))
            self.assertEqual(poll.reply(version, line), expected)
            with self.assertRaises(RuntimeError):
                poll.reply(version, poll.SOURCE)
        with self.assertRaises(RuntimeError):
            poll.reply(3, line)


if __name__ == "__main__":
    unittest.main()
