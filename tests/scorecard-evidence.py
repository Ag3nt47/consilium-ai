"""Fail-closed pure tests; the installed trial supplies the real records."""
from copy import deepcopy
from pathlib import Path
import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import scorecard_evidence as e

calls, histories = [], {"project": [], "other": []}
ids = {}
tasks = {}
for i, (scope, action, titles) in enumerate(e.STAGES):
    call = {"stage": i, "answer": e.choices(i)[0], "input": 1100, "output": 40}
    calls.append(call)
    events = histories[scope]
    seq = len(events) + 1
    events.extend([{"sender": "human", "kind": "message", "seq": seq, "text": e.request(i)},
                   {"sender": e.MEMBER, "kind": "message", "seq": seq + 1, "text": call["answer"], "usage":
                    {"input_tokens": 1100, "output_tokens": 40, "total_tokens": 1140}}])
    pieces = []
    for title in titles:
        if action != "drop":
            ids[title] = len(ids) + 1
            tasks[title] = {"title": title, "id": ids[title], "owner": e.MEMBER, "status": action}
        else:
            del tasks[title]
        pieces.append({"blocked": "is blocked on", "done": "finished", "drop": "removed"}[action] +
                      " #%d %s" % (ids[title], title))
    events.append({"sender": "consilium", "kind": "system", "seq": seq + 2,
                   "text": "Tasks: " + e.NAME + " " + "; ".join(pieces) + ". Progress: fixture"})
board = {"board": {"tasks": list(tasks.values())}}
assert e.verify_history(histories, calls, board) == ids

def reject(fn):
    try:
        fn()
    except RuntimeError:
        return
    raise AssertionError("Invalid receipt accepted")

for field, wrong in [("input_tokens", 999), ("total_tokens", 1), ("output_tokens", 41)]:
    changed = deepcopy(histories)
    changed["project"][1]["usage"][field] = wrong
    reject(lambda: e.verify_history(changed, calls, board))
for key in ["owner", "status", "id", "title"]:
    changed = deepcopy(board)
    changed["board"]["tasks"][0][key] = "wrong"
    reject(lambda: e.verify_history(histories, calls, changed))
for pos in [0, 1, 2]:
    changed = deepcopy(histories)
    del changed["project"][pos]
    reject(lambda: e.verify_history(changed, calls, board))
summary = """Consilium scorecard: conversations in the project primary, fixture.
  Turns: 4 answered
  Tokens: 4.4k in, 160 out (4 turns reported)
  Tasks: 5 of 5 finished (100%)
  Command boxes: none
Only task counts and completion comparisons are filtered to “Code”, estimated from current board titles.
No cost is shown: Consilium holds no price for any AI.
Different AIs are given different work, so these figures are not a fair ranking."""
assert e.verify_summary(summary, calls, "project", "code") == "Tasks: 5 of 5 finished (100%)"
for left, right in [("primary", "other"), ("4 answered", "5 answered"), ("4.4k in", "3.3k in"),
                    ("5 of 5", "4 of 5"), ("Command boxes: none", "Command boxes: 1 run"),
                    ("“Code”", "“Writing”"), ("not a fair ranking", "ranked"), ("No cost is shown", "Estimated price")]:
    reject(lambda: e.verify_summary(summary.replace(left, right), calls, "project", "code"))
reject(lambda: e.verify_summary(summary + "\ntest amber", calls, "project", "code"))
print("Scorecard evidence: live-history and copied-summary fixtures; 19 negative controls")
