"""Independent worker receipt and CLI prompt controls. No app, profile or waiting required."""
from copy import deepcopy
import unittest

from linux_worker import verify
from worker_pilot import ANSWERS, STEPS, TITLE, check_prompt


def capture():
    def attempt(warm, end, at=0, duration=40):
        return dict(warm=warm, end=end, at=at, took_ms=duration, first_ms=12)

    steps = [dict(text=t, result=None, counted=0, tries=[]) for t in STEPS]
    steps[0].update(result=ANSWERS[0], counted=1, tries=[attempt(False, "done")])
    steps[1].update(counted=1, tries=[attempt(True, "working")])
    started = dict(session="one", status="running", access="read", agent="gpt", stall_minutes=3,
                   after_restart=False, id="job", title=TITLE, conversation="chat",
                   folder="folder", created_at=1, steps=deepcopy(steps))
    steps[1]["tries"][0]["end"] = "cut_off"
    paused = dict(started, status="paused", steps=deepcopy(steps))
    steps[1]["tries"].append(attempt(True, "done"))
    steps[1]["result"] = ANSWERS[1]
    steps[2].update(counted=1, tries=[attempt(True, "stalled", 1000, 181000)])
    stalled = dict(paused, steps=deepcopy(steps), status="queued", session=None,
                   note="no sign of life for 3 minutes", not_before=192000)
    steps[2]["tries"].append(attempt(False, "done", 194000))
    steps[2].update(result=ANSWERS[2], counted=2)
    done = dict(stalled, status="done", steps=deepcopy(steps), session="two")
    calls = [dict(step=step, resumed=0 < i < 4, session="two" if i == 4 else "one", at=i if i < 4 else 195)
             for i, step in enumerate([1, 2, 2, 3, 3])]
    return started, paused, stalled, done, calls


class Worker(unittest.TestCase):
    def test_recovery(self):
        verify(*capture())

    def test_refuse_wrong_capture(self):
        for index, change in enumerate((
            lambda a, b, c, d, e: b.update(status="running"),
            lambda a, b, c, d, e: b["steps"][0].update(result="Replaced"),
            lambda a, b, c, d, e: b["steps"][1]["tries"][0].update(end="done"),
            lambda a, b, c, d, e: c.update(session="one"),
            lambda a, b, c, d, e: c.update(not_before=180000),
            lambda a, b, c, d, e: c["steps"][2]["tries"][0].update(took_ms=179999),
            lambda a, b, c, d, e: d["steps"][2].update(counted=3),
            lambda a, b, c, d, e: d["steps"][2]["tries"][1].update(warm=True),
            lambda a, b, c, d, e: d["steps"][2]["tries"][1].update(at=191999),
            lambda a, b, c, d, e: d.update(folder="different"),
            lambda a, b, c, d, e: e.append(e[3]),
            lambda a, b, c, d, e: e[2].update(session="other"),
            lambda a, b, c, d, e: e[4].update(at=180),
        )):
            with self.subTest(index=index):
                args = capture()
                change(*args)
                with self.assertRaises(RuntimeError):
                    verify(*args)

    def test_cold_retry_and_warm_resume(self):
        retry = "An earlier try at this step was cut off."
        step2 = retry + "\nSTEP 2 OF 3, DO THIS NOW:\nName the color."
        step3 = ("JOB: Spring ledger\nWHAT IT BROUGHT:\nIris\nWHAT IT BROUGHT:\nViolet\n"
                 + retry + "\nSTEP 3 OF 3, DO THIS NOW:\nName the month.")
        self.assertEqual(check_prompt(2, step2, "first", "first"), 2)
        self.assertEqual(check_prompt(4, step3, None, "first"), 3)
        for args in [(2, step2, "other"), (2, step2.replace(retry, ""), "first"),
                     (4, step3, "first"), (4, step3.replace("Iris", "Rose"), None)]:
            with self.assertRaises(RuntimeError):
                check_prompt(*args, "first")


if __name__ == "__main__":
    unittest.main()
