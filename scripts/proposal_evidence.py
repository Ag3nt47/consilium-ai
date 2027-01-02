"""Independent evidence checks for one synthetic, never-pushed Git proposal."""
from pathlib import Path
import re
import subprocess

TITLE = "Replace jade in palette.txt with blue, cyan or navy. Keep the second line unchanged."
SUBJECT = dict(title=TITLE, source="list", detail="")
CHECK = "python3 verify.py"
FAIL = "FAILED palette.txt uses jade"
ORIGINAL = "shade=jade\ncount=7\n"
MEMBERS = {"lark": "Lark Writer", "wren": "Wren Reviewer"}
PLAN = "FILES: palette.txt\nPROPOSAL: "
EDIT = "@@FILE palette.txt\n@@FIND\nshade=jade\n@@WITH\nshade="
FILES = {
    "palette.txt": ORIGINAL,
    "TODO.md": "- [ ] " + TITLE + "\n",
    ".consilium/checks.txt": CHECK + "\n",
    "verify.py": (
        "from pathlib import Path\n"
        "data = Path('palette.txt').read_bytes()\n"
        "if data not in (b'shade=blue\\ncount=7\\n', b'shade=cyan\\ncount=7\\n', b'shade=navy\\ncount=7\\n'):\n"
        "    raise SystemExit('FAILED palette.txt uses jade')\n"
    ),
}


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def git(path, *args):
    return subprocess.check_output(["git", *args], cwd=path, timeout=12, text=True).strip()


def make_project(path):
    path.mkdir()
    git(path, "init", "--quiet", "-b", "main")
    git(path, "config", "user.name", "Proposal Fixture")
    git(path, "config", "user.email", "proposal@localhost")
    for file, data in FILES.items():
        target = path / file
        target.parent.mkdir(exist_ok=True)
        target.write_bytes(data.encode())
    git(path, "add", "--all")
    git(path, "commit", "--quiet", "-m", "Record palette constraint")
    check = subprocess.run(["python3", "verify.py"], cwd=path, timeout=10, capture_output=True, text=True)
    require(check.returncode == 1 and check.stderr.strip() == FAIL, "Initial check did not reproduce")
    return git(path, "rev-parse", "HEAD")


def verify_project(path, base, one=None, replacement=None, merged=False):
    expected = FILES.copy()
    require(git(path, "branch", "--show-current") == "main" and not git(path, "remote")
            and not git(path, "status", "--porcelain", "--untracked-files=all"), "Unexpected checkout or remote")
    branches = {"main"}
    if one:
        tip = one["commit"]
        branch = "consilium/update-" + one["id"][:8]
        branches.add(branch)
        require(isinstance(tip, str) and re.fullmatch("[0-9a-f]{40}", tip)
                and git(path, "rev-parse", "refs/heads/" + branch) == tip
                and git(path, "show", "-s", "--format=%P", tip) == base
                and git(path, "diff", "--no-renames", "--name-only", base, tip) == "palette.txt"
                and git(path, "diff", "--summary", base, tip) == "", "Unexpected proposal branch, parent or files")
        updated = ORIGINAL.replace("jade", replacement)
        require(subprocess.check_output(["git", "show", tip + ":palette.txt"], cwd=path, timeout=12)
                == updated.encode(), "Model edit and Git blob differ")
        if merged:
            require(git(path, "show", "-s", "--format=%P", "HEAD") == base + " " + tip
                    and not git(path, "diff", "--name-only", "HEAD", tip), "Wrong merge parents or content")
            expected["palette.txt"] = updated
    if not merged:
        require(git(path, "rev-parse", "HEAD") == base, "Proposal changed the checkout before merge approval")
    require(set(git(path, "for-each-ref", "--format=%(refname:short)", "refs/heads").splitlines()) == branches,
            "Unexpected branch count")
    for file, data in expected.items():
        target = path / file
        require(not target.is_symlink() and target.read_bytes() == data.encode(), "Unexpected project bytes")
    if merged:
        subprocess.run(["python3", "verify.py"], cwd=path, timeout=10, check=True)


def run_action(path, base):
    return dict(do="run", project=str(path), base=base, subject=SUBJECT,
                writers=["lark"], reviewer="wren", checks=[CHECK])


def merge_action(path, base, one):
    return dict(do="merge", run=one["id"], job="update:" + one["id"], project=str(path),
                commit=one["commit"], onto=base, into="main", files=["palette.txt"], title=one["says"])


def verify_card(card, mark, chat, action):
    request = card["request"]
    require(card["conversation"] == chat and card["feature"] == "update_proposals" and card["action"] == action
            and re.fullmatch("[0-9a-f]{12}", mark) and request.startswith("[HUMAN_ONLY] ")
            and request.endswith("(once, ask " + mark + ")") and action["project"] in request,
            "Unexpected request binding or scope")
    labels = ([TITLE, *MEMBERS.values(), CHECK, action["base"][:10]] if action["do"] == "run"
              else [action["onto"][:10], action["commit"][:10], "palette.txt", "consilium/update-" + action["run"][:8]])
    require(all(value in request for value in labels), "Missing action details on question")


def verify_proposal(one, chat, path, base, calls, state="ready"):
    require([(who, step) for who, step, _, _ in calls] == [("lark", "plan"), ("lark", "edit"), ("wren", "review")],
            "Expected exactly two writer requests and one independent review")
    plan, edit, review = [c[2] for c in calls]
    require(plan.startswith(PLAN) and re.fullmatch(r"[A-Za-z]{1,14}(?: [A-Za-z]{1,14}){3,16}\.", plan[len(PLAN):])
            and one["says"] == plan[len(PLAN):], "Plan mismatch")
    color = re.fullmatch(re.escape(EDIT) + "(blue|cyan|navy)\n@@END", edit)
    require(color and review == "REVIEW: pass" and one["review"] == "It passed.", "Edit or verdict mismatch")
    require(all(type(c[3]) is int and c[3] > 0 for c in calls) and one["tokens"] == sum(c[3] for c in calls),
            "Usage does not match inference receipts")
    expected = run_action(path, base)
    del expected["do"]
    expected.update(state=state, conversation=chat, files=["palette.txt"], why=None, tried=[{"by": "lark", "why": None}])
    require(all(one.get(key) == val for key, val in expected.items()) and re.fullmatch("[0-9a-f]{32}", one["id"])
            and FAIL in one["before"] and CHECK in one["before"] and CHECK + " passed" in one["after"]
            and "not counted" not in one["after"], "Unexpected proposal identity, approvals or check evidence")
    return color[1]
