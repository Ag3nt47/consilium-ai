"""Local positive and negative controls for the installed optimization evidence."""
from copy import deepcopy
from pathlib import Path
from shutil import copytree
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import evolution_evidence as ev


def rejected(check, *args, **kwargs):
    try:
        check(*args, **kwargs)
    except RuntimeError:
        return
    raise AssertionError("Accepted invalid evidence")


def exercise(root):
    project = root / "project"
    base = ev.make_project(project)
    ev.project_check(project, base)
    trial = copytree(project, root / "profile/night/evolve-aaaaaaaa")
    log = root / "samples"

    def sample(width, command):
        ev.git(trial, "clean", "-fd")
        (trial / "pack.py").write_text(ev.source(width))
        return subprocess.check_output(command.split(), text=True, cwd=trial).strip()

    def measure(width):
        ev.require(sample(width, ev.MEASURE) == "SCORE: " + str(ev.COUNT // width), "Wrong score")

    one = deepcopy(ev.run_action(project, base))
    del one["do"]
    start = dict(number=0, made="start", commit=base, score=ev.score(ev.START))
    one.update(id="a" * 32, conversation="chat", state="ready", why=None,
               candidates=[start], tokens=117, best=2, proof=[ev.score(2), ev.score(8)])
    calls, measured = [], set()
    # Known edits exercise the evidence checker only. The desktop receives live model output.
    for i, width in enumerate([2, 4, 8, 1, 8, 3, 1, 6, 7, 8]):
        if i:
            reply = f"IDEA: Try this packet size.\n@@FILE pack.py\n@@FIND\nWIDTH = 2\n@@WITH\nWIDTH = {width}\n@@END"
            calls.append((0, 2, reply, 13))
            idea, target = ev.edit(reply, 2)
            duplicate = target in measured
            one["candidates"].append(dict(number=i, round=(i + 2) // 3, made="changed", parents=[0],
                                          by="iris", idea=idea, why=ev.SAME if duplicate else None,
                                          score=None if duplicate else ev.score(target)))
        if width not in measured:
            sample(width, ev.CHECK)
            for _ in range(3):
                measure(width)
            measured.add(width)
    for _ in range(5):
        measure(2)
        measure(8)
    samples = log.read_text().splitlines()
    ev.require(ev.verify(one, project, base, "chat", calls, samples) == 8, "Wrong winner")
    for change in (dict(tokens=116), dict(best=1), dict(proof=one["proof"][::-1]), dict(state="merged"),
                   dict(checks=[]), dict(plan=dict(ev.PLAN, files=["check.py"])), dict(base="b" * 40)):
        rejected(ev.verify, dict(one, **change), project, base, "chat", calls, samples)
    for i, change in [(0, dict(commit="c" * 40)), (1, dict(idea="Different idea.")),
                      (2, dict(score=ev.score(7))), (3, dict(parents=[1])),
                      (4, dict(score=ev.score(8))), (7, dict(round=2)), (9, dict(by="another"))]:
        broken = deepcopy(one)
        broken["candidates"][i].update(change)
        rejected(ev.verify, broken, project, base, "chat", calls, samples)
    for wrong in [samples[1:], samples[:-1], samples[:4] + [samples[0]] + samples[4:],
                  samples[:-2] + samples[-2:][::-1]]:
        rejected(ev.verify, one, project, base, "chat", calls, wrong)
    rejected(ev.verify, one, project, base, "chat", calls[:-1], samples)
    reply = calls[0][2]
    for bad in [reply.replace("pack.py", "count.py"), reply + "\nextra",
                reply.replace("4", "9"), reply.replace("4", "2"), reply.replace("2", "3")]:
        rejected(ev.edit, bad, 2)

    branch = "consilium/evolve-aaaaaaaa"
    ev.git(project, "switch", "--quiet", "-c", branch)
    (project / "pack.py").write_text(ev.source(8))
    ev.git(project, "commit", "--quiet", "-am", "Try this packet size")
    tip = one["commit"] = ev.git(project, "rev-parse", "HEAD")
    ev.git(project, "switch", "--quiet", "main")
    ev.project_check(project, base, one, 8)
    rejected(ev.project_check, project, base, one, 7)
    mark = "d" * 12
    action = ev.merge_action(project, base, one)
    request = f"[HUMAN_ONLY] {project} {base[:10]} {tip[:10]} pack.py {branch} (once, ask {mark})"
    card = dict(conversation="chat", feature="evolve_code", action=action, request=request)
    ev.verify_card(card, mark, "chat", action)
    rejected(ev.verify_card, card, mark, "chat", dict(action, commit=base))
    rejected(ev.verify_card, card, "f" * 12, "chat", action)
    ev.git(project, "merge", "--quiet", "--no-ff", "--no-edit", branch)
    ev.project_check(project, base, one, 8, merged=True)
    rejected(ev.project_check, project, base, one, 8)
    (project / "count.py").write_text("print(1)")
    rejected(ev.project_check, project, base, one, 8, merged=True)
    print("Verified real local Git, checks and sample sequence. Rejected tampered trial and merge evidence.")


with TemporaryDirectory() as folder:
    exercise(Path(folder).resolve())
