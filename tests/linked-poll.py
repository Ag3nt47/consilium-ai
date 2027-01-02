"""Reject misdirected, replayed or extra HUD replies even if the other journal looks right."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from uuid import uuid4

import linked_cards as cards
import linked_poll as poll


def identifier():
    return str(uuid4())


def histories(case=None):
    left, right = [], []
    owner, mirror = identifier(), identifier()
    if case:
        turns = [case.ask, case.card] + ([None, case.ack] if case.ack else [])
    else:
        turns = [poll.SOURCE, poll.card(1), None, poll.card(2), None, poll.ACK]
    for i, text in enumerate(turns):
        replying = i in (2, 4)
        home, copy = identifier(), identifier()
        if replying:
            event = left[i - 1]["id"]
            answer = poll.vote(i // 2, event) if not case else dict(case.answer(), recipient=dict(
                agent="orchid", node="node-blue", event=event, handle="@orchid-blue"))
            text = poll.PREFIX + json.dumps(answer)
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


class LinkedCards(unittest.TestCase):
    def test_complete_matrix_without_commands(self):
        display = {"chart", "table", "stats", "steps", "kanban", "tree", "matrix", "timeline", "map"}
        self.assertEqual(set(cards.ACTIONS), {"form", "diff", "approval"})
        self.assertEqual(cards.ACTIONS["approval"], ("reject", {}))
        self.assertEqual(cards.MODES, {"card-" + kind for kind in display | set(cards.ACTIONS)})
        workflow = Path(__file__).resolve().parents[1] / ".github/workflows/linux-linked-harness.yml"
        modes = workflow.read_text().split("cards) modes=(", 1)[1].split(")", 1)[0].split()
        self.assertCountEqual(modes, cards.MODES)
        for case in map(cards.Case, modes):
            with self.subTest(kind=case.kind):
                self.assertNotIn('"command"', case.card)
                self.assertEqual(case.reply(0, case.ask), case.card)
                left, right, owner, mirror = histories(case)
                poll.check(left[:2], right[:2], owner, mirror, finished=False, case=case)
                poll.check(left, right, owner, mirror, finished=True, case=case)
                if case.kind in display:
                    self.assertIsNone(case.ack)
                    with self.assertRaises(RuntimeError):
                        case.reply(1, poll.PREFIX + case.id)
                else:
                    self.assertEqual(case.reply(1, left[2]["text"]), case.ack)
                    with self.assertRaises(RuntimeError):
                        case.reply(2, left[2]["text"])
                for side in (left, right):
                    with self.assertRaises(RuntimeError):
                        side.append(dict(side[0], id=identifier(), text=poll.PREFIX + "{}", seq=10))
                        poll.check(left, right, owner, mirror, finished=True, case=case)
                    side.pop()

    def test_bad_actors_actions_and_triggers_fail_on_both_sides(self):
        for kind in cards.ACTIONS:
            case = cards.Case("card-" + kind)
            for mutation in ("recipient", "action", "payload", "version", "trigger", "local", "request"):
                with self.subTest(kind=kind, mutation=mutation):
                    left, right, owner, mirror = histories(case)
                    answer = json.loads(left[2]["text"][len(poll.PREFIX):])
                    if mutation == "recipient":
                        answer["recipient"]["event"] = right[1]["id"]
                    elif mutation == "action":
                        answer["action"] = "approve_once"
                    elif mutation == "payload":
                        answer["payload"] = {"extra": True}
                    elif mutation == "version":
                        answer["version"] = 2
                    elif mutation == "trigger":
                        right[3]["trigger"] = left[1]["id"]
                    elif mutation == "local":
                        right[2]["to"] = [poll.PILOT]
                    else:
                        left[2]["requests"] = ["unexpected"]
                    left[2]["text"] = right[2]["text"] = poll.PREFIX + json.dumps(answer)
                    with self.assertRaises(RuntimeError):
                        poll.check(left, right, owner, mirror, finished=True, case=case)

    def test_schema_defaults_cannot_hide_wrong_data(self):
        expected = [{"title": "Blue"}, {"title": "Red"}]
        actual = [dict(field, enabled=True) for field in expected]
        self.assertTrue(cards.contains(actual, expected))
        for value in ([], actual[:1], actual + actual, actual[::-1], [{}, actual[1]]):
            self.assertFalse(cards.contains(value, expected))
        self.assertFalse(cards.contains(1, True))


if __name__ == "__main__":
    unittest.main()
