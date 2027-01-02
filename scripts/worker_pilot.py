#!/usr/bin/python3
"""Read-only stand-in for the CLI protocol in a disposable Linux worker profile."""
import json
import os
from pathlib import Path
import socket
import sys
import time
import uuid


STEPS = ["Name the flower.", "Name the color.", "Name the month."]
ANSWERS = ["Iris", "Violet", "April"]
TITLE = "Spring ledger"


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def check_prompt(index, prompt, resume, session):
    step = [1, 2, 2, 3, 3][index]
    require(prompt.count("DO THIS NOW:") == 1
            and "STEP %d OF 3, DO THIS NOW:\n%s" % (step, STEPS[step - 1]) in prompt, "Wrong step")
    warm = index in (1, 2, 3)
    require(resume == (session if warm else None), "Wrong session")
    require(("An earlier try at this step was cut off." in prompt) == (index in (2, 4)), "Wrong retry notice")
    require(("JOB: " + TITLE in prompt) == (not warm), "Wrong job context")
    for answer in ANSWERS[:2]:
        require(("WHAT IT BROUGHT:\n" + answer in prompt) == (index == 4), "Wrong previous results")
    return step


def run(root, args):
    item, = (root / "profile" / "workers").glob("*.json")
    require(os.environ.get("CONSILIUM_WORKER_LAUNCH", "").startswith(item.stem + ":")
            and Path.cwd() == root / "project" and args[0] == "exec" and args[-1] == "-"
            and args[args.index("-s") + 1] == "read-only" and args[args.index("-C") + 1] == str(Path.cwd())
            and "--ephemeral" not in args and "--dangerously-bypass-approvals-and-sandbox" not in args,
            "Unexpected worker launch")
    reply = Path(args[args.index("-o") + 1])
    require(reply.parent.parent == root / "tmp" and reply.name == "reply.txt"
            and reply.parent.name.startswith("consilium-") and reply.resolve() == reply, "Unexpected reply folder")
    index = len(list(root.glob("call-*.json")))
    session = (root / "session").read_text()
    resume = args[args.index("resume") + 1] if "resume" in args else None
    step = check_prompt(index, sys.stdin.read(4096), resume, session)
    if index == 4:
        session = str(uuid.uuid4())
    print(json.dumps({"type": "thread.started", "thread_id": session}), flush=True)
    print(json.dumps({"type": "turn.started"}), flush=True)
    with (root / ("call-%d.json" % index)).open("x") as out:
        json.dump(dict(step=step, pid=os.getpid(), session=session, resumed=bool(resume), at=time.monotonic()), out)
    if index in (1, 3):
        # The desktop must stop this process before the fixture's own timeout.
        time.sleep(250)
        raise RuntimeError("Worker outlived its deadline")
    with reply.open("x") as out:
        out.write(ANSWERS[step - 1])
    print(json.dumps({"type": "turn.completed", "usage": {"input_tokens": 12, "output_tokens": 1}}))


if __name__ == "__main__":
    root = Path.home().parent
    require(root.name == "worker" and root.parent.name.startswith("preflight-")
            and Path(__file__).resolve() == Path.home() / ".codex/bin/codex"
            and os.geteuid() != 0 and [name for _, name in socket.if_nameindex()] == ["lo"],
            "Disposable trial only")
    if sys.argv[1:2] != ["exec"]:
        # No account, login, catalog or usage service in this trial.
        sys.exit(1)
    try:
        run(root, sys.argv[1:])
    except Exception as error:
        (root / "refused").write_text(str(error) if isinstance(error, RuntimeError) else type(error).__name__)
        sys.exit(2)
