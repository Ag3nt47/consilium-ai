"""Test the installed proposal verifier with positive and corrupted receipts."""
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import proposal_evidence as ev


class Proposal(TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "project"
        self.base = ev.make_project(self.path)
        self.action = ev.run_action(self.path, self.base)

    def test_different_card_is_never_approved(self):
        mark = "f" * 12
        words = " ".join(["[HUMAN_ONLY]", str(self.path), ev.TITLE, *ev.MEMBERS.values(),
                          ev.CHECK, self.base[:10], "(once, ask " + mark + ")"])
        card = dict(feature="update_proposals", conversation="chat", request=words, action=self.action)
        ev.verify_card(card, mark, "chat", self.action)
        for change in [dict(conversation="elsewhere"), dict(feature="other"), dict(request=words[1:]),
                       dict(action=dict(self.action, reviewer=None)), dict(request=words.replace(ev.CHECK, ""))]:
            with self.assertRaises(RuntimeError):
                ev.verify_card({**card, **change}, mark, "chat", self.action)

    def test_receipts_and_real_git_graph(self):
        ev.verify_project(self.path, self.base)
        proposal = "Change the palette shade."
        one = dict(self.action, id="e" * 32, state="ready", conversation="chat", files=["palette.txt"],
                   why=None, tried=[dict(by="lark", why=None)], review="It passed.", tokens=360,
                   says=proposal, before=ev.CHECK + " fails: " + ev.FAIL, after=ev.CHECK + " passed")
        calls = [("lark", "plan", ev.PLAN + proposal, 110), ("lark", "edit", ev.EDIT + "cyan\n@@END", 120),
                 ("wren", "review", "REVIEW: pass", 130)]

        def verify(item, answers):
            return ev.verify_proposal(item, "chat", self.path, self.base, answers)

        self.assertEqual(verify(one, calls), "cyan")
        for change in [dict(tokens=359), dict(says="Other"), dict(after="not counted"), dict(before=""),
                       dict(writers=["wren"]), dict(reviewer="lark"), dict(files=["verify.py"]), dict(base="0" * 40),
                       dict(state="failed"), dict(tried=[]), dict(review=None), dict(why="failed")]:
            with self.assertRaises(RuntimeError):
                verify({**one, **change}, calls)
        for altered in [calls[:-1], calls + calls, calls[:2] + [("lark", "review", "REVIEW: pass", 130)],
                        calls[:2] + [("wren", "review", "REVIEW: fix", 130)],
                        [calls[0], ("lark", "edit", ev.EDIT + "cyan\n@@END\nextra", 120), calls[-1]]]:
            with self.assertRaises(RuntimeError):
                verify(one, altered)
        branch = "consilium/update-eeeeeeee"
        git = lambda *args: ev.git(self.path, *args)
        git("switch", "--quiet", "-c", branch)
        (self.path / "palette.txt").write_text(ev.ORIGINAL.replace("jade", "cyan"))
        git("commit", "--quiet", "-am", proposal)
        one["commit"] = git("rev-parse", "HEAD")
        git("switch", "--quiet", "main")
        ev.verify_project(self.path, self.base, one, "cyan")
        with self.assertRaises(RuntimeError):
            ev.verify_project(self.path, self.base, one, "navy")
        git("merge", "--quiet", "--no-ff", "-m", proposal, branch)
        with self.assertRaises(RuntimeError):
            ev.verify_project(self.path, self.base, one, "cyan")
        ev.verify_project(self.path, self.base, one, "cyan", merged=True)
        (self.path / "verify.py").write_text("pass\n")
        with self.assertRaises(RuntimeError):
            ev.verify_project(self.path, self.base, one, "cyan", merged=True)


if __name__ == "__main__":
    main()
