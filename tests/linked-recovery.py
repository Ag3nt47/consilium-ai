"""Synthetic controls for the installed filing-guard evidence checks."""
from copy import deepcopy
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from uuid import uuid4

import linked_recovery as trial


class Recovery(unittest.TestCase):
    def setUp(self):
        self.owner, self.mirror = str(uuid4()), str(uuid4())
        self.source = "baseline"
        self.left = [dict(id=str(uuid4()), conversation=self.owner, seq=i, ts=100 + i, kind="message",
                          sender="human", text=text, to=[], requests=[])
                     for i, text in enumerate([self.source, *trial.WAITING, trial.AFTER], 1)]
        self.right = [dict(e, id=str(uuid4()), conversation=self.mirror, via="blue",
                           source_event="ev:node-blue/" + e["id"]) for e in self.left]

    def verify(self, owner, mirror, **state):
        return trial.checked(owner, mirror, self.owner, self.mirror, self.source, **state)

    def test_exact_recovery_and_fresh_send(self):
        self.verify(self.left[:3], self.right[:1], blocked=True, followup=False)
        self.verify(self.left[:3], self.right[:3], followup=False)
        self.assertEqual(self.verify(self.left, self.right), [self.left, self.right])
        with self.assertRaises(RuntimeError):
            self.verify(self.left[:3], self.right[:2], blocked=True, followup=False)
        for rows in (self.right[:-1], self.right + [self.right[1]], self.right[::-1]):
            with self.assertRaises(RuntimeError):
                self.verify(self.left, rows)

    def test_reject_wrong_source_destination_order_time_and_side_effects(self):
        for change in (dict(id=self.left[1]["id"]), dict(source_event=self.right[0]["source_event"]),
                       dict(via="other"), dict(ts=1), dict(conversation=self.owner), dict(seq=1),
                       dict(sender="pilot"), dict(to=["pilot"]), dict(requests=["ask"]), dict(attachments=["file"])):
            with self.subTest(fields=list(change)), self.assertRaises(RuntimeError):
                right = deepcopy(self.right)
                right[1].update(change)
                self.verify(self.left, right)

    def test_inbox_requires_both_original_packets(self):
        waiting = self.left[1:3]
        packets = [dict(node_id="node-blue", kind="chat", id=str(uuid4()),
                        payload=dict(e, source_event="ev:node-blue/" + e["id"])) for e in waiting]
        self.assertTrue(trial.saved_batch(packets, waiting))
        self.assertFalse(trial.saved_batch(packets[:1], waiting))
        for bad in (packets[::-1], packets + packets[:1], [dict(packets[0], node_id="node-amber"), packets[1]]):
            with self.assertRaises(RuntimeError):
                trial.saved_batch(bad, waiting)
        packets[1]["payload"]["id"] = str(uuid4())
        with self.assertRaises(RuntimeError):
            trial.saved_batch(packets, waiting)

    def test_require_the_armed_handoff_and_live_ready_identity(self):
        with TemporaryDirectory() as tmp:
            profile = Path(tmp)
            parent = dict(pid=7, generation="linux:22", exe=trial.BINARY)
            child = dict(pid=9, generation="linux:78", exe=trial.BINARY)
            nonce = uuid4().hex
            build = dict(version="fixture")
            request = dict(nonce=nonce, data=tmp, parent=parent, stalled=True, kind="restart",
                           payload=dict(target=trial.BINARY, build=build))
            ready = dict(nonce=str(uuid4()), data=tmp, process=child, launched_executable=trial.BINARY, build=build)
            guard = profile / "watchdog"
            helper = guard / ("handoff-" + nonce)
            gui = guard / ("startup-" + ready["nonce"])
            helper.mkdir(parents=True)
            gui.mkdir()
            (helper / "request.json").write_text(json.dumps(request))
            (helper / "armed.json").write_text(json.dumps(dict(nonce=nonce)))
            (gui / "starting.json").write_text(json.dumps(ready))
            (gui / "ready.json").write_text(json.dumps(ready))
            log = guard / "relaunch.log"
            log.write_text("restart other confirmed startup for fixture")
            self.assertIsNone(trial.replacement(profile, parent))
            log.write_text("restart " + nonce + " confirmed startup for fixture")
            with patch.object(trial, "identity", return_value=child) as identity:
                self.assertEqual(trial.replacement(profile, parent), 9)
                identity.return_value = dict(child, generation="linux:88")
                with self.assertRaises(RuntimeError):
                    trial.replacement(profile, parent)
                identity.return_value = child
                for change in (dict(stalled=False), dict(kind="update"), dict(parent=child), dict(data=tmp + "/other")):
                    (helper / "request.json").write_text(json.dumps(dict(request, **change)))
                    with self.assertRaises(RuntimeError):
                        trial.replacement(profile, parent)


if __name__ == "__main__":
    unittest.main()
