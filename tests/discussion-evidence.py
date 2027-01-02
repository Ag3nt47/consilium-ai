"""Positive and negative controls for discussion receipts, saved holds and restore points."""
from copy import deepcopy
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import discussion_evidence as ev
from evolution_evidence import git, require


def rejects(fn, *args):
    try:
        fn(*args)
    except RuntimeError:
        return
    raise AssertionError("Invalid receipt accepted")


chat = "fixture"
log = []


def message(sender, text, kind="message", **other):
    n = len(log) + 1
    log.append(dict(id=str(n), seq=n, conversation=chat, sender=sender, kind=kind, text=text, **other))


def ballot(number):
    return f"I recommend a blue palette with {number} columns for the activity summary."


message("human", ev.ASK, to=list(ev.MEMBERS))
calls = []
for i, who in enumerate(["iris", "wren", "iris", "wren", "iris"], 1):
    calls.append((who, (i + 1) // 2, ballot(i), 100 + i, i > 2))
    message(who, ballot(i), usage={"total_tokens": 100 + i})
why = ev.MEMBERS["iris"] + " gave the same answer 3 times"
message("consilium", "I stopped the AIs here, because they go round in circles: " + why, "system")
held = {chat: dict(at=140, everywhere=False)}
trip = dict(ts=139, files=[], why=why, seq=6)
watch = dict(since=1, states=[dict(past=True)], tripped=trip)
require(ev.verify(chat, log, watch, held, calls) == "iris", "Wrong repeating member")
for change in [dict(why="someone else"), dict(seq=5), dict(ts=141), dict(files=["draft.txt"])]:
    rejects(ev.verify, chat, log, dict(watch, tripped=dict(trip, **change)), held, calls)
for changed in [{}, {chat: dict(at=140, everywhere=True)}]:
    rejects(ev.verify, chat, log, watch, changed, calls)
rejects(ev.verify, chat, log[:-1], watch, held, calls)
rejects(ev.verify, chat, log, watch, held, calls[:-1])
for i, changed in [(1, dict(sender="wren")), (2, dict(text=ballot(5))), (3, dict(seq=1)),
                   (4, dict(usage=dict(total_tokens=999))), (5, dict(via="peer"))]:
    broken = deepcopy(log)
    broken[i].update(changed)
    rejects(ev.verify, chat, broken, watch, held, calls)
rejects(ev.verify, chat, log, watch, held, calls[:-1] + [(*calls[-1][:-1], False)])
rejects(ev.validate_ballot, ballot(4) + "\nother")
previous = log.copy()
message("human", ev.RESUME, to=list(ev.MEMBERS))
message("iris", ballot(6), usage=dict(total_tokens=117))
message("wren", ballot(7), usage=dict(total_tokens=118))
fresh = [("iris", 1, ballot(6), 117, True), ("wren", 1, ballot(7), 118, True)]
after = dict(watch, since=8, states=[{"past": False}])
ev.verified_restart(chat, log, previous, after, {}, fresh, trip)
rejects(ev.verified_restart, chat, log, previous, after, held, fresh, trip)
rejects(ev.verified_restart, chat, log, previous, watch, {}, fresh, trip)
rejects(ev.verified_restart, chat, log, previous, after, {}, fresh, dict(trip, ts=200))

rejects(ev.verified_restart, chat, log, previous, after, {}, fresh[:1], trip)
rejects(ev.verified_restart, chat, log, previous, after, {}, fresh[::-1], trip)
rejects(ev.verified_restart, chat, log, previous, after, {}, fresh[:1] * 2, trip)

with TemporaryDirectory() as tmp:
    project = Path(tmp).resolve() / "project"
    base, staged = ev.make_project(project)
    states = []
    history = []
    for i, draft in enumerate([ev.DRAFT, ev.EDIT, ev.DRAFT, ev.EDIT]):
        (project / "draft.txt").write_text(draft + "\n")
        history.append(draft)
        ev.check_project(project, base, staged, draft)
        # Create test restore points and restore the staged caption alone.
        git(project, "add", "draft.txt")
        tree = git(project, "write-tree")
        git(project, "restore", "--staged", "draft.txt")
        tip = git(project, "commit-tree", tree, "-p", base, "-m", "Snapshot")
        git(project, "update-ref", f"refs/consilium/breaker-{chat}-{i}", tip)
        point = dict(branch="main", repo=str(project), head=base, commit=tip)
        states.append(dict(id=i, by="iris" if i in (0, 3) else "you", points=[point], files=tree))
        saved = dict(workspace=str(project), next=i + 1, states=states)
        ev.check_points(project, base, chat, saved, history)
        ev.check_project(project, base, staged, draft)
    rejects(ev.check_points, project, base, chat, saved, [ev.DRAFT] * 4)
    rejects(ev.check_project, project, base, staged, ev.DRAFT)
    git(project, "add", "draft.txt")
    rejects(ev.check_project, project, base, staged, ev.EDIT)
print("Checked real Git snapshots, held and resumed journals and rejection of altered evidence.")
