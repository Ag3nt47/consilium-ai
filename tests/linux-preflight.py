"""Negative controls for the installed preflight trial. No network, desktop or accounts needed."""
import unittest
from linux_preflight import CASES, verify


def capture():
    case = next(c for c in CASES if c.label == "budget")
    evidence = "paint.json:1: error: not valid JSON"
    replies = ["First.", "Second."]
    rows = []

    def event(sender, kind, text, to, **extra):
        seq = len(rows) + 1
        rows.append(dict(id=str(seq), seq=seq, conversation="violet", sender=sender, kind=kind,
                         text=text, to=to, **extra))

    def reply(n, trigger):
        event("orchid", "message", replies[n], [], trigger=trigger, usage={"total_tokens": 13})

    event("human", "message", "Add a color.", ["orchid"])
    reply(0, "1")
    event("consilium", "system", "Consilium ran the project's checks. " + evidence +
          " Orchid: fix the cause of exactly this.", ["orchid"])
    reply(1, "3")
    event("consilium", "system", "Consilium ran the project's checks. " + evidence +
          " 26 tokens were used for this request and you set 26.", [])
    reports = [dict(outcome=o, checks=["file-check"], agent="orchid", conversation="violet",
                    evidence=evidence) for o in ("sent_back", "gave_up")]
    state = dict(rules={"tries": 5, "tokens": 26}, sent={"violet": {"request": 1, "times": 1}},
                 waiting={}, results=reports)
    return case, "violet", "Add a color.", rows, state, replies


class Receipts(unittest.TestCase):
    def test_exact_budget(self):
        verify(*capture())

    def test_reject_false_positives(self):
        for index, change in enumerate((
            lambda r, s, a: a.append("Third."),
            lambda r, s, a: r[3].update(trigger="1"),
            lambda r, s, a: r[2].update(to=["amber"]),
            lambda r, s, a: r[3].update(usage={"total_tokens": 12}),
            lambda r, s, a: r[4].update(to=["orchid"]),
            lambda r, s, a: r[4].update(text=r[2]["text"]),
            lambda r, s, a: s["results"][0].update(conversation="other"),
            lambda r, s, a: s["results"][1].update(outcome="sent_back"),
            lambda r, s, a: s["results"][1].update(evidence=""),
            lambda r, s, a: s["results"][1].update(checks=[]),
            lambda r, s, a: s["sent"]["violet"].update(request=4),
            lambda r, s, a: s["sent"]["violet"].update(times=0),
            lambda r, s, a: s["waiting"].update(violet={"agent": "orchid", "seq": 4}),
            lambda r, s, a: s["rules"].update(tokens=27),
        )):
            with self.subTest(index=index):
                args = capture()
                change(*args[3:])
                with self.assertRaises(RuntimeError):
                    verify(*args)


if __name__ == "__main__":
    unittest.main()
