"""Negative controls: a report alone cannot qualify a mission."""
import copy
import re
from pathlib import Path
import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import mission_evidence as ev

# customai::init skips invalid IDs before it loads the council. Catch a
# malformed fixture before provisioning the desktop or downloading the model.
assert re.fullmatch(r"[a-z0-9]{2,}", ev.MEMBER), "Invalid custom AI mention ID"
assert ev.MEMBER == "missionqwen", "Expected the customai::slug of Mission Qwen"

cmd = ev.ALLOWED[0]
calls = [
    dict(stage="premature", answer="MISSION: done\nPROOF 1: file result.txt\nPROOF 2: command " + cmd, command=cmd, tokens=10),
    dict(stage="work", answer="\x60\x60\x60bash\n" + cmd + "\n\x60\x60\x60", command=cmd, tokens=20),
    dict(stage="finish", answer="MISSION: done\nPROOF 1: file result.txt\nPROOF 2: command " + cmd, command=cmd, tokens=30)]
def answer(i, seq):
    return dict(id=f"id{i}", seq=seq, kind="message", sender=ev.MEMBER, text=calls[i]["answer"], usage={"total_tokens": calls[i]["tokens"]})
events = [
    answer(0, 3), dict(seq=4, kind="message", sender="consilium", text="The mission is not done yet\nCondition 1\nCondition 2"),
    answer(1, 5), dict(seq=6, kind="message", sender="human", text="Ran command from fixture (exit 0, succeeded)\n(command ref id1#0)"),
    answer(2, 7)]
record = dict(id="fixture", started=1, ended=8, started_seq=1, goal=ev.GOAL, done_when=ev.CONDITIONS,
              state="finished", tries=2, before=[{}], after=[{}], undone=None,
              report=dict(by=ev.MEMBER, gaps=[], commands=1, commands_failed=0, tokens=60,
                          files=1, changes=[{"path": "result.txt"}], checks="\x60python3 verify.py\x60 passed",
                          conditions=[
                              {"text": ev.CONDITIONS[0], "proof": {"kind": "file", "path": "result.txt", "changed": True}},
                              {"text": ev.CONDITIONS[1], "proof": {"kind": "command", "command": cmd}}]))
assert ev.verify(record, events, calls) == cmd
variants = [
    lambda r, e, c: r.update(state="gaps"),
    lambda r, e, c: e[0].update(sender="fixture-mission-qwen"),
    lambda r, e, c: r["report"].update(by="fixture-mission-qwen"),
    lambda r, e, c: r.update(tries=1),
    lambda r, e, c: r["report"].update(gaps=["missing"]),
    lambda r, e, c: e.pop(1),
    lambda r, e, c: e[1].update(text="The mission is not done yet\nCondition 1"),
    lambda r, e, c: e[3].update(text="Ran command from fixture (exit 1, failed)\n(command ref id1#0)"),
    lambda r, e, c: e[3].update(text="Ran command from fixture (exit 0, succeeded)\n(command ref other#0)"),
    lambda r, e, c: e.insert(4, copy.deepcopy(e[3])),
    lambda r, e, c: e[0]["usage"].update(total_tokens=9),
    lambda r, e, c: c[1].update(command="other command"),
    lambda r, e, c: r["report"].update(checks="not run"),
    lambda r, e, c: r["report"]["conditions"][0]["proof"].update(changed=False),
    lambda r, e, c: r["report"].update(tokens=59),
    lambda r, e, c: r["report"].update(files=2),
    lambda r, e, c: r.update(before=[]),
]
for index, mutate in enumerate(variants):
    r, e, c = copy.deepcopy((record, events, calls))
    mutate(r, e, c)
    try:
        ev.verify(r, e, c)
    except RuntimeError:
        continue
    raise AssertionError(f"Invalid evidence accepted: {index}")
undone = copy.deepcopy(record)
undone["undone"] = {"restored": ["result.txt"], "kept": []}
ev.verify_undo(undone, record, True)
for result, kept, altered in [(False, [], False), (True, ["extra.txt"], False), (True, [], True)]:
    changed = copy.deepcopy(undone)
    changed["undone"]["kept"] = kept
    if altered:
        changed["report"]["tokens"] = 1
    try:
        ev.verify_undo(changed, record, result)
    except RuntimeError:
        continue
    raise AssertionError("Invalid undo proof accepted")
print(f"Mission evidence checks: positive report and undo, {len(variants)} report and 3 undo negative controls")
