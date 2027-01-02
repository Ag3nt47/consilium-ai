"""Adversarial receipt checks, with no desktop, account or model."""
from copy import deepcopy
import json
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import skill_handoff_evidence as ev

note = json.loads((ROOT / "docs/offline-skills.json").read_text())["python-symbols"]
raw = (f"## runbook:label\n{ev.LABEL}\n## python-symbols\n" +
       "\n".join(note[k] for k in ("summary", "command", "guidance")) + "\n").encode()
text = ev.handoff(raw)
generated = dict(response="BIRCH-91", usage=dict(total_tokens=127))
marks = ["a" * 12, "b" * 12]
questions = [
    f"[HUMAN_ONLY] Skill vault: send runbook:label, tool:python-symbols to vaultqwen in this chat: "
    f"455 characters, checksum 67af673980a52e77. It answers them (once, ask {mark})" for mark in marks
]


def event(seq, body, sender="consilium", kind="message", **other):
    return dict(seq=seq, id=str(seq), text=body, sender=sender, kind=kind, conversation="fixture", **other)


events = [
    event(1, "REQUEST: " + questions[0], requests=questions[:1]),
    event(2, "Approved: " + questions[0], "human"),
    event(3, ev.REFUSAL, kind="system"),
    event(4, "REQUEST: " + questions[1], requests=questions[1:]),
    event(5, "Approved: " + questions[1], "human"),
    event(6, text, kind="system", to=[ev.MEMBER]),
    event(7, generated["response"], ev.MEMBER, trigger="6", usage=generated["usage"]),
]


class Evidence(unittest.TestCase):
    def test_card(self):
        saved = dict(conversation="fixture", feature="skill_vault", request=questions[0],
                     action={"do": "handoff", "ids": ev.IDS, "sha256": ev.DIGEST, "chars": 455, "to": ev.MEMBER})
        self.assertEqual(ev.card(saved, marks[0], "fixture"), questions[0])
        for change in [dict(to="another"), dict(chars=454), dict(ids=ev.IDS[::-1]),
                       dict(sha256=ev.DIGEST[:-1] + "0")]:
            with self.assertRaises(RuntimeError):
                ev.card(dict(saved, action=dict(saved["action"], **change)), marks[0], "fixture")

    def test_approval_binding(self):
        def row(i):
            return [("".join(questions[i].casefold().split()), None), ("approvethisrequest", i + 1)]
        self.assertEqual(ev.approval(row(0) + row(1), marks[1]), 2)
        self.assertEqual(ev.approval(row(1) + row(0), marks[1]), 2)
        self.assertIsNone(ev.approval(row(0), marks[1]))
        self.assertIsNone(ev.approval(row(1)[:1] + row(0), marks[1]))
        with self.assertRaises(RuntimeError):
            ev.approval(row(1) + row(1), marks[1])

    def test_transport(self):
        def payload(prompt):
            return dict(model=ev.MEMBER, messages=[dict(role="system", content="test"), dict(role="user", content=prompt)])
        ev.delivery(payload("Before\n" + text), text)
        for change in [text.replace("BIRCH-91", "CEDAR-87"), text + text, text + "\nPINE-26", text[:-1]]:
            with self.assertRaises(RuntimeError):
                ev.delivery(payload(change), text)
        with self.assertRaises(RuntimeError):
            ev.handoff(raw[:-1])

    def test_receipts(self):
        ev.receipts(events[:-1], "fixture", questions, ["2", "5"], text)
        ev.receipts(events, "fixture", questions, ["2", "5"], text, generated)
        for i, patch in [(1, dict(via="remote")), (2, dict(seq=6)), (2, dict(text="")), (3, dict(requests=[])),
                         (4, dict(id="2")), (5, dict(to=["wrong"])), (5, dict(text=text + " ")),
                         (6, dict(trigger="5")), (6, dict(text="different")), (6, dict(usage=dict(total_tokens=5)))]:
            case = deepcopy(events)
            case[i].update(patch)
            with self.assertRaises(RuntimeError):
                ev.receipts(case, "fixture", questions, ["2", "5"], text, generated)
        for case in [events[:-1], events + [events[-1]], events + [events[-2]]]:
            with self.assertRaises(RuntimeError):
                ev.receipts(case, "fixture", questions, ["2", "5"], text, generated)


if __name__ == "__main__":
    unittest.main()
