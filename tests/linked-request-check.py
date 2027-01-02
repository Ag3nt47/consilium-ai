"""Positive and negative controls for the disposable two-profile trial."""
from copy import deepcopy
import unittest
from uuid import uuid4

import linked_request_check as trial


class MirroredDecision(unittest.TestCase):
    def setUp(self):
        self.owner, self.mirror = str(uuid4()), str(uuid4())

        def record(chat, seq, sender, text, **more):
            return dict(id=str(uuid4()), conversation=chat, seq=seq, kind="message", sender=sender,
                        text=text, requests=[trial.QUESTION] if text == trial.REQUEST else [], to=[], **more)

        ask = record(self.owner, 1, "human", trial.SOURCE)
        ask["to"] = [trial.PILOT]
        request = record(self.owner, 2, trial.PILOT, trial.REQUEST, trigger=ask["id"])
        copied = [dict(e, id=str(uuid4()), conversation=self.mirror, via="blue",
                       source_event="ev:node-blue/" + e["id"]) for e in (ask, request)]
        copied[1]["trigger"] = copied[0]["id"]
        denial = record(self.mirror, 3, "human", trial.DENIAL)
        mirrored = record(self.owner, 3, "human", trial.DENIAL, via="amber",
                          source_event="ev:node-amber/" + denial["id"])
        self.left = [ask, request, mirrored]
        self.right = copied + [denial]
        self.decision = denial["id"]

    def check(self, left, right, decided=True):
        return trial.check(left, right, self.owner, self.mirror, decided=decided)

    def test_before_and_after_denial(self):
        self.check(self.left[:2], self.right[:2], False)
        self.assertEqual(self.check(self.left, self.right), self.decision)
        self.right[1]["trigger"] = self.right[0]["source_event"]
        self.assertEqual(self.check(self.left, self.right), self.decision)
        with self.assertRaises(RuntimeError):
            self.check(self.left, self.right, False)

    def test_reject_changed_or_misrouted_events(self):
        for side, index, change in [
            (0, 0, {"to": []}), (0, 1, {"trigger": "wrong"}),
            (1, 1, {"source_event": self.right[0]["source_event"]}), (1, 1, {"via": "amber"}),
            (1, 1, {"trigger": "wrong"}), (1, 1, {"requests": []}), (1, 1, {"sender": "human"}),
            (0, 2, {"via": None}), (0, 2, {"source_event": "ev:node-amber/" + self.right[0]["id"]}),
            (0, 2, {"text": "Approved: " + trial.QUESTION}), (1, 2, {"text": "Denied: other"}),
            (1, 2, {"source_event": "ev:node-blue/" + self.left[2]["id"]}),
            (0, 2, {"trigger": self.left[1]["id"]}), (1, 2, {"to": [trial.PILOT]}),
            (0, 2, {"conversation": self.mirror}), (1, 2, {"id": self.left[2]["id"]}),
            (1, 2, {"seq": 1}), (1, 2, {"attachments": [trial.DRAFT]})
        ]:
            with self.subTest(side=side, index=index, fields=list(change)):
                pair = deepcopy([self.left, self.right])
                pair[side][index].update(change)
                with self.assertRaises(RuntimeError):
                    self.check(*pair)

    def test_reject_extra_or_missing_decisions_on_either_side(self):
        for side in (0, 1):
            for delta in ("extra", "missing"):
                pair = deepcopy([self.left, self.right])
                if delta == "extra":
                    pair[side].append(dict(pair[side][-1], id=str(uuid4()), seq=4))
                else:
                    pair[side].pop()
                with self.assertRaises(RuntimeError):
                    self.check(*pair)

    def test_require_confirmed_receipt_for_the_exact_pair(self):
        checkpoint = dict(map={"node-blue/" + self.owner: self.mirror}, chat_confirmed=[self.decision])
        self.assertTrue(trial.confirmed(checkpoint, self.owner, self.mirror, self.decision))
        for change in ({"map": {}}, {"chat_confirmed": ["wrong"]}, {"chat_confirmed": self.decision},
                       {"chat_pending": {self.mirror: [self.decision]}},
                       {"chat_unsent": {self.mirror: [self.decision]}},
                       {"chat_uncertain": {self.mirror: [self.decision]}}):
            self.assertFalse(trial.confirmed({**checkpoint, **change}, self.owner, self.mirror, self.decision))


if __name__ == "__main__":
    unittest.main()
