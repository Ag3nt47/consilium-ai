"""Receipt mutations plus actual Git and Node controls, without model or desktop dependencies."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import windows_night_shift as night


def sample(index):
    writer, reviewer = night.MEMBERS[index], night.MEMBERS[1 - index]
    title = night.TITLES[index]
    job = dict(state="ready", title=title, tries=index, by=writer, who=[writer], reviewer=reviewer,
               review=dict(by=reviewer, passed=True, said=""), why=None, files=1, names=[night.OUTPUTS[index]],
               conversation="room", copy="checkout", mission=str(index))
    events, missions, calls = [], [], {}

    def post(sender, text, to=None, trigger=None, kind="message"):
        num = len(events) + 1
        event = dict(id=f"e{num}", seq=num, conversation="room", sender=sender, kind=kind,
                     text=text, to=to or [], trigger=trigger)
        events.append(event)
        return event["id"]

    for attempt in range(index + 1):
        goal = title + " Leave their files alone"
        if attempt:
            goal += "\n- “Aster stamp”: stamp.txt\n" + night.CONFLICT
        started = len(events)
        request = post("human", "MISSION: " + goal, [writer])
        calls[attempt, "work"] = night.boxes(index, attempt)[0]
        edit = post(writer, calls[attempt, "work"], trigger=request)
        receipt = post("human", f"Ran command from {writer}'s message (exit 0, succeeded)\n(command ref {edit}#0)",
                       [writer], edit)
        command = night.commands(index, attempt)[0]
        calls[attempt, "proof"] = night.proofs(index, command, attempt)[0]
        post(writer, calls[attempt, "proof"], trigger=receipt)
        report = dict(by=writer, commands=1, commands_failed=0, gaps=[], checks="`node stamp.cjs check` passed",
                      conditions=[dict(text=night.GOALS[0], proof=dict(kind="file", path=night.OUTPUTS[attempt], changed=True)),
                                  dict(text=night.GOALS[1], proof=dict(kind="command", command=command))])
        missions.append(dict(id=str(attempt), started_seq=started, reviewed=len(events), goal=goal, workspace=job["copy"],
                             state="finished", tries=1, before=[{}], after=[{}], done_when=night.GOALS, report=report))
        post("consilium", "Mission report: finished", kind="system")
        if attempt < index:
            post("consilium", "Check these file claims before continuing:\n- stamp.txt, which “Aster stamp” changed first",
                 kind="system")
    job["review_from"] = len(events)
    invitation = post("consilium", "Night shift review: " + title, [reviewer], kind="system")
    calls[index, "review"] = night.REVIEW[1]
    post(reviewer, calls[index, "review"], trigger=invitation)
    return job, missions, events, calls


class Night(unittest.TestCase):
    def test_receipts(self):
        for index in (0, 1):
            night.verify_job(index, *sample(index))

    def test_bad_receipts(self):
        for mutate in (
            lambda j, m, e, c: j.update(reviewer=j["by"]),
            lambda j, m, e, c: j.update(tries=0),
            lambda j, m, e, c: j.update(review_from=e[-1]["seq"]),
            lambda j, m, e, c: j["review"].update(passed=False),
            lambda j, m, e, c: m[1].update(goal=night.TITLES[1]),
            lambda j, m, e, c: m[1]["report"].update(checks="`file-check` passed"),
            lambda j, m, e, c: m[0]["report"]["conditions"][0]["proof"].update(changed=False),
            lambda j, m, e, c: e[2].update(trigger="other"),
            lambda j, m, e, c: e[2].update(text="exit 1"),
            lambda j, m, e, c: e[-1].update(sender=j["by"]),
            lambda j, m, e, c: e[-1].update(trigger=e[0]["id"]),
            lambda j, m, e, c: e[1].update(text="```powershell\nnode unapproved.cjs\n```"),
            lambda j, m, e, c: e[5].update(text="missing claim"),
            lambda j, m, e, c: e[3].update(source_event="foreign"),
            lambda j, m, e, c: c.update({(1, "proof"): c[0, "proof"]}),
        ):
            data = sample(1)
            mutate(*data)
            with self.subTest(mutate=mutate), self.assertRaises(RuntimeError):
                night.verify_job(1, *data)

    def test_actual_branch_delivery(self):
        git = night.git
        with tempfile.TemporaryDirectory() as tmp:
            project = Path(tmp, "project")
            base, staged = night.setup_project(project)
            jobs, stamps = [], []
            for index in (0, 1):
                job = dict(id=str(index) * 8, base=base)
                copy = Path(tmp, str(index))
                git(project, "clone", "-q", "--no-tags", "--", str(project), str(copy))
                git(copy, "remote", "remove", "origin")
                git(copy, "switch", "-qc", night.branch(job))
                for attempt in range(index + 1):
                    command = night.commands(index, attempt)[index]
                    if not attempt:
                        stamps.append(command.split()[-1])
                    for step in (command, night.CHECK):
                        subprocess.run(step.split(), cwd=copy, check=True, timeout=10)
                    git(copy, "add", ".")
                    git(copy, "-c", "user.name=Trial", "-c", "user.email=trial@localhost", "commit", "-qm", "Stamp")
                job["commit"] = git(copy, "rev-parse", "HEAD")
                git(project, "fetch", "-q", "--no-tags", "--no-write-fetch-head", str(copy),
                    job["commit"] + ":refs/heads/" + night.branch(job))
                jobs.append(job)
            night.check_delivery(project, base, staged, jobs, stamps)
            jobs[1]["commit"] = git(project, "rev-parse", night.branch(jobs[1]) + "^")
            git(project, "update-ref", "refs/heads/" + night.branch(jobs[1]), jobs[1]["commit"])
            with self.assertRaises(RuntimeError):
                night.check_delivery(project, base, staged, jobs, stamps)


if __name__ == "__main__":
    unittest.main()
