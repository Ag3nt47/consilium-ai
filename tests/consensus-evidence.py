"""Validate both majorities, a split, abstentions and altered receipts without a model."""
from copy import deepcopy
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import consensus_evidence as ev


def rejects(fn, *args):
    try:
        fn(*args)
    except RuntimeError:
        return
    raise AssertionError("Invalid receipt was accepted")


def record(sender, text, kind="message", **extra):
    i = len(log) + 1
    log.append(dict(id=str(i), seq=i, sender=sender, text=text, kind=kind, conversation=chat, **extra))


chat = "fixture"
members = list(ev.MEMBERS)
log = []
record("human", ev.ASK, to=members)
for who in members:
    record(who, "", "seen", seen=[log[0]["id"]])
calls = []
for i, who in enumerate(members, 1):
    ev.check_request(who, ev.ASK, calls, False)
    answer = f"I recommend a blue palette with {i} columns for the activity summary."
    calls.append((who, answer, i + 100))
    record(who, answer, usage=dict(total_tokens=i + 100))
recorded = dict(id="round", what="consensus", agents=members, conversation=chat,
                phase="first", after=0, auditor=None, ended="", agreed=None, items=[])
state = dict(presets={chat: "consensus"}, rounds={chat: recorded}, over=[])
first = ev.verify(chat, log, state, calls)
rejects(ev.verify, chat, log, state, calls[:1] * 2)
rejects(ev.verify, chat, log, dict(state, presets={}), calls)
for name in members:
    prompt = ev.ASK + "\n" + ev.STEP
    for i, (who, answer, _) in enumerate(calls, 1):
        label = ev.MEMBERS[who] + (" (you)" if who == name else "")
        prompt += f"\n[{label}] {answer}\n{i}. the answer of {ev.MEMBERS[who]}"
    ev.check_request(name, prompt, calls, True)
    rejects(ev.check_request, name, prompt.replace("2 columns", "7 columns"), calls, True)
    rejects(ev.check_request, name, prompt.replace("2. the answer", "1. the answer"), calls, True)
    rejects(ev.check_request, name, prompt, calls + [(name, "VOTE: 0", 1)], True)
for a in range(3):
    for b in range(3):
        log = first[1].copy()
        record("consilium", ev.STEP, "system", to=members)
        for who in members:
            other = next(e for e in log[3:5] if e["sender"] != who)
            record(who, "", "seen", seen=[other["id"]])
        posted = calls.copy()
        for who, pick in zip(members, (a, b)):
            answer = f"VOTE: {pick}\nWHY: Compact."
            posted.append((who, answer, 300))
            record(who, answer, usage=dict(total_tokens=300))
        winner = a == b and a > 0
        summary = (f"Consensus: all 2 name {ev.MEMBERS[members[a - 1]]}'s answer." if winner else
                   "No consensus: no answer has more than half of the votes. The choice is yours.")
        record("consilium", summary, "system")
        items = [dict(by=who, number=i, points=int(a == i) + int(b == i), text="")
                 for i, who in enumerate(members, 1)]
        done = dict(recorded, phase="over", after=5, items=items, ended=summary, agreed=winner)
        final = dict(state, rounds={}, over=[done])
        assert ev.verify(chat, log, final, posted, first) == ([a, b], summary)
        assert ev.verify(chat, log, final, calls[::-1] + posted[2:][::-1], first) == ([a, b], summary)
        for change in [dict(id="other"), dict(agreed=not winner), dict(after=4), dict(phase="second"),
                       dict(items=items[::-1]), dict(items=[dict(items[0], points=9), items[1]])]:
            rejects(ev.verify, chat, log, dict(final, over=[dict(done, **change)]), posted, first)
        for i, change in [(3, dict(id="new")), (5, dict(to=["iris"])), (8, dict(sender="wren")),
                          (8, dict(usage=dict(total_tokens=1))), (9, dict(via="peer")), (10, dict(text="No consensus:")),
                          (6, dict(seen=[log[3]["id"]])), (7, dict(seen=[])), (6, dict(usage={"total_tokens": 1})),
                          (6, dict(text="invented")), (7, dict(sender="iris")), (6, dict(kind="error"))]:
            broken = deepcopy(log)
            broken[i].update(change)
            rejects(ev.verify, chat, broken, final, posted, first)
        rejects(ev.verify, chat, log, final, posted + posted[-1:], first)
        rejects(ev.verify, chat, log[:-1], final, posted, first)

        # The installed desktop recorded one status before the vote request
        # and one between replies. The CLI snapshot still ends at sequence 5.
        resumed = deepcopy(log)
        for seq in (6, 11):
            resumed.insert(seq - 1, dict(id=f"status-{seq}", conversation=chat, sender="consilium",
                                         kind="system", text="Local status", to=[]))
        for seq, event in enumerate(resumed, 1):
            event["seq"] = seq
        restarted = dict(final, over=[dict(done, after=6)])
        assert ev.verify(chat, resumed, restarted, posted, first) == ([a, b], summary)
        for boundary in (5, 7):
            rejects(ev.verify, chat, resumed, dict(final, over=[dict(done, after=boundary)]), posted, first)
        for change in [dict(to=members), dict(text=ev.STEP), dict(usage={"total_tokens": 1}),
                       dict(trigger="1"), dict(sender="wren"), dict(via="peer")]:
            broken = deepcopy(resumed)
            broken[5].update(change)
            rejects(ev.verify, chat, broken, restarted, posted, first)
        broken = deepcopy(resumed)
        broken[5], broken[7] = broken[7], broken[5]
        broken[5]["seq"], broken[7]["seq"] = 6, 8
        rejects(ev.verify, chat, broken, restarted, posted, first)
for bad in ["VOTE: 3\nWHY: bad.", "VOTE: 1", "VOTE: 1, 2\nWHY: Bad.", "VOTE: 1\nWHY: Yes.\nVOTE: 2"]:
    rejects(ev.vote, bad)
print("Verified all nine vote pairs, including abstentions, and rejected altered prompts, journals and tallies.")
