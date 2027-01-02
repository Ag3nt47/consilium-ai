"""Validate a complete trial against the synthetic project, raw model replies and independent score log."""
from pathlib import Path
import re
import subprocess


GOAL = "Reduce packet count. Keep all records in order and use at most 8 records per packet."
CHECK = "python3 check.py"
MEASURE = "python3 count.py"
MEMBERS = {"iris": "Iris Qwen"}
PLAN = dict(goal=GOAL, files=["pack.py"], measure=MEASURE, reading="score", better="lower",
            rounds=3, children=3, agents=["iris"])
COUNT = 840
START = 2
SAME = "It is the same as one that was tried already."


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def git(path, *args):
    return subprocess.check_output(["git", *args], cwd=path, timeout=12, text=True).strip()


def source(width):
    require(type(width) is int and 1 <= width <= 8, "Bad width")
    return (f"WIDTH = {width}\n\n"
            "def packets(records):\n"
            "    for i in range(0, len(records), WIDTH):\n"
            "        yield records[i:i + WIDTH]\n")


def files(project):
    # Only pack.py reaches the model. These two fixed commands log exactly what
    # ran in the copy and leave a sentinel a clean next repetition must remove.
    guard = (
        "from pathlib import Path\n"
        "import sys\n"
        "sys.dont_write_bytecode = True\n"
        "from pack import WIDTH, packets\n"
        f"root = Path({str(project.parent)!r})\n"
        "if not Path.cwd().is_relative_to(root / 'profile' / 'night'):\n"
        "    raise SystemExit('outside the disposable trial copy')\n"
        "with Path('previous-sample.txt').open('x') as marker:\n"
        "    marker.write('must be cleaned before the next run')\n"
    )
    check = guard + (
        "for size in list(range(40)) + [105, 839, 840, 841]:\n"
        "    data = list(range(size))\n"
        "    groups = list(packets(data))\n"
        "    if any(not 1 <= len(g) <= 8 for g in groups) or sum(groups, []) != data:\n"
        "        raise SystemExit('lost, reordered or oversized packet')\n"
        "with (root / 'samples').open('a') as out:\n"
        "    print('check', WIDTH, file=out)\n"
    )
    measure = guard + (
        f"score = sum(1 for group in packets(range({COUNT})))\n"
        "with (root / 'samples').open('a') as out:\n"
        "    print('score', WIDTH, score, file=out)\n"
        "print('SCORE:', score)\n"
    )
    return {"pack.py": source(START), "check.py": check, "count.py": measure, ".consilium/checks.txt": CHECK + "\n"}


def make_project(path):
    path.mkdir()
    git(path, "init", "--quiet", "-b", "main")
    git(path, "config", "user.name", "Packet Fixture")
    git(path, "config", "user.email", "packets@localhost")
    for name, content in files(path).items():
        target = path / name
        target.parent.mkdir(exist_ok=True)
        target.write_text(content)
    git(path, "add", "--all")
    git(path, "commit", "--quiet", "-m", "Pack records in pairs")
    return git(path, "rev-parse", "HEAD")


def project_check(path, base, one=None, width=None, merged=False):
    expected = files(path)
    require(git(path, "branch", "--show-current") == "main" and not git(path, "remote")
            and not git(path, "tag") and not git(path, "status", "--porcelain", "--untracked-files=all"),
            "Unexpected checkout or remote")
    branches = {"main"}
    if one:
        tip = one["commit"]
        branch = "consilium/evolve-" + one["id"][:8]
        branches.add(branch)
        require(re.fullmatch("[0-9a-f]{40}", tip) and git(path, "rev-parse", "refs/heads/" + branch) == tip
                and git(path, "show", "-s", "--format=%P", tip) == base
                and git(path, "diff", "--no-renames", "--name-only", base, tip) == "pack.py"
                and git(path, "diff", "--summary", base, tip) == "", "Wrong branch, parent or files")
        require(subprocess.check_output(["git", "show", tip + ":pack.py"], cwd=path, timeout=12)
                == source(width).encode(), "Wrong winner code")
        if merged:
            require(git(path, "show", "-s", "--format=%P", "HEAD") == base + " " + tip
                    and not git(path, "diff", "--name-only", "HEAD", tip), "Wrong merge parents or content")
            expected["pack.py"] = source(width)
    if not merged:
        require(git(path, "rev-parse", "HEAD") == base, "Original project changed before merge")
    require(set(git(path, "for-each-ref", "--format=%(refname:short)", "refs/heads").splitlines()) == branches,
            "Unexpected branch count")
    for name, content in expected.items():
        require(not (path / name).is_symlink() and (path / name).read_bytes() == content.encode(),
                "Unexpected project bytes")


def run_action(project, base):
    return dict(do="run", project=str(project), base=base, checks=[CHECK], plan=PLAN)


def merge_action(project, base, one):
    return dict(do="merge", run=one["id"], job="evolve:" + one["id"], project=str(project),
                commit=one["commit"], onto=base, into="main", files=["pack.py"], title=GOAL + " (measured, 9 trials)")


def verify_card(card, mark, chat, action):
    request = card["request"]
    require(card["conversation"] == chat and card["feature"] == "evolve_code" and card["action"] == action
            and re.fullmatch("[0-9a-f]{12}", mark) and request.startswith("[HUMAN_ONLY] ")
            and request.endswith("(once, ask " + mark + ")") and action["project"] in request,
            "Unexpected request binding or scope")
    labels = ([GOAL, "up to 9 changes", "pack.py", *MEMBERS.values(), CHECK, MEASURE, action["base"][:10]]
              if action["do"] == "run" else [action["onto"][:10], action["commit"][:10],
                                            "pack.py", "consilium/evolve-" + action["run"][:8]])
    require(all(value in request for value in labels), "Missing action details on question")


def edit(reply, previous):
    pattern = (r"IDEA: ([A-Za-z]{1,14}(?: [A-Za-z]{1,14}){3,13}\.)\n@@FILE pack\.py\n@@FIND\nWIDTH = "
               + str(previous) + r"\n@@WITH\nWIDTH = ([1-8])\n@@END")
    result = re.fullmatch(pattern, reply)
    require(result and int(result[2]) != previous, "Unexpected model output")
    return result[1], int(result[2])


def score(width):
    return {"value": COUNT // width, "spread": 0}


def verify(one, project, base, chat, calls, samples, state="ready"):
    identity = run_action(project, base)
    del identity["do"]
    identity.update(conversation=chat, state=state, why=None)
    require(all(one[k] == v for k, v in identity.items()) and re.fullmatch("[0-9a-f]{32}", one["id"])
            and len(one["candidates"]) == 10 and len(calls) == 9, "Incomplete run or wrong plan")
    require(all(type(tokens) is int and tokens > 0 for _, _, _, tokens in calls)
            and one["tokens"] == sum(c[3] for c in calls), "Token receipt mismatch")
    start, *attempts = one["candidates"]
    require(start["number"] == 0 and start["made"] == "start" and start["commit"] == base
            and start["score"] == score(START), "Wrong baseline")
    widths = [START]
    measured = {START: 0}
    for i, (candidate, call) in enumerate(zip(attempts, calls), 1):
        parent, old, answer, _ = call
        require(type(parent) is int and 0 <= parent < i and old == widths[parent]
                and parent in measured.values() and candidate["parents"][0] == parent,
                "Wrong candidate parent")
        idea, width = edit(answer, old)
        require(candidate["number"] == i and candidate["round"] == (i + 2) // 3 and candidate["by"] == "iris"
                and candidate["idea"] == idea and candidate["made"] in ("changed", "combined"),
                "Wrong candidate provenance")
        if width in measured:
            require(candidate["score"] is None and candidate["why"] == SAME, "Repeated change received a score")
        else:
            require(candidate["score"] == score(width) and candidate["why"] is None, "Unexpected candidate score")
            measured[width] = i
        widths.append(width)
    best = max(measured)
    require(best > START and len(measured) >= 3 and one["best"] == measured[best]
            and one["proof"] == [score(START), score(best)], "No verified improvement")
    wanted = []
    for width in measured:
        wanted += [f"check {width}"] + [f"score {width} {COUNT // width}"] * 3
    wanted.extend([f"score {START} {COUNT // START}", f"score {best} {COUNT // best}"] * 5)
    require(samples == wanted, "Actual checks, scores or alternating comparison differ")
    return best
