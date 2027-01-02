"""Cross-check a Qwen discussion against its journal, stop record and Git restore points."""
from collections import Counter
import re

from evolution_evidence import git, require


MEMBERS = {"iris": "Iris Qwen", "wren": "Wren Qwen"}
ROUNDS = 6
ASK = ("Discuss the activity summary. Choose a blue, green, amber or red palette and one through "
       "nine columns. Vote with a single sentence on each turn.")
RESUME = "The first vote is closed. Give a single fresh ballot for a small display."
BALLOT = re.compile(r"I recommend a (blue|green|amber|red) palette with [1-9] columns for the activity summary\.")
DRAFT = "Initial layout"
EDIT = "Manual change made while stopped"
STAGED = "Pending caption"


def make_project(project):
    project.mkdir()
    git(project, "init", "--quiet", "-b", "main")
    git(project, "config", "user.name", "Layout Fixture")
    git(project, "config", "user.email", "layout@localhost")
    (project / "caption.txt").write_text("Caption\n")
    (project / "draft.txt").write_text(DRAFT + "\n")
    git(project, "add", "caption.txt", "draft.txt")
    git(project, "commit", "--quiet", "-m", "Initial layout")
    (project / "caption.txt").write_text(STAGED + "\n")
    git(project, "add", "caption.txt")
    return git(project, "rev-parse", "HEAD"), git(project, "write-tree")


def check_project(project, base, staged_tree, draft):
    require(git(project, "branch", "--show-current") == "main" and not git(project, "remote")
            and not git(project, "tag") and git(project, "branch", "--format=%(refname:short)") == "main"
            and git(project, "rev-parse", "HEAD") == base and git(project, "write-tree") == staged_tree,
            "Branch, HEAD, index or remotes changed")
    require((project / "caption.txt").read_text() == STAGED + "\n"
            and (project / "draft.txt").read_text() == draft + "\n"
            and not git(project, "ls-files", "--others", "--exclude-standard")
            and git(project, "diff", "--name-only") == ("draft.txt" if draft == EDIT else ""),
            "Unexpected working files")


def check_points(project, base, chat, watched, drafts):
    states = watched["states"]
    require(len(states) == len(drafts) and watched["workspace"] == str(project)
            and watched["next"] == len(states), "Wrong snapshot count or workspace")
    for i, (state, draft) in enumerate(zip(states, drafts)):
        actor = state["by"]
        require(state["id"] == i and (actor in MEMBERS if i == 0 or i == 3 else actor == "you"),
                "Unexpected state or actor")
        point, = state["points"]
        tip = git(project, "rev-parse", f"refs/consilium/breaker-{chat}-{i}")
        require(point["repo"] == str(project) and point["head"] == base and point["commit"] == tip
                and point["branch"] == "main" and git(project, "show", "-s", "--format=%P", tip) == base
                and state["files"] == git(project, "rev-parse", tip + "^{tree}")
                and git(project, "ls-tree", "--name-only", tip) == "caption.txt\ndraft.txt"
                and git(project, "show", tip + ":caption.txt") == STAGED
                and git(project, "show", tip + ":draft.txt") == draft, "Unexpected restore point")


def validate_ballot(text):
    found = BALLOT.fullmatch(text)
    require(found and len(text) >= 40, "Unexpected ballot")
    return found[1]


def verify(chat, log, watched, held, calls):
    require(len({event["id"] for event in log}) == len(log) and all(
        event["seq"] == i and event["conversation"] == chat and not event.get("via")
        for i, event in enumerate(log, 1)), "Non-local or out-of-order journal")
    question, *answers = [event for event in log if event["kind"] == "message"]
    require(question["sender"] == "human" and set(question["to"]) == set(MEMBERS)
            and question["text"] == ASK and watched["since"] == question["seq"], "Wrong question")
    require(3 < len(answers) < ROUNDS * len(MEMBERS) and len(calls) == len(answers),
            "Missing ballot or discussion ran to the limit")
    counts, rounds = Counter(), Counter()
    for answer, (who, turn, ballot, total, saw_peer) in zip(answers, calls):
        color = validate_ballot(ballot)
        rounds[who] += 1
        counts[who, color] += 1
        require(who in MEMBERS and answer["sender"] == who and answer["text"] == ballot
                and turn == rounds[who] <= ROUNDS and answer["usage"]["total_tokens"] == total and total > 0
                and (turn == 1 or saw_peer), "Unmatched Qwen answer or missing peer context")
        if answer != answers[-1]:
            require(counts[who, color] < 3, "Earlier repetition did not stop the discussion")
    require(set(rounds) == set(MEMBERS) and min(rounds.values()) >= 2 and counts[who, color] == 3,
            "Wrong participant or repetition threshold")
    why = MEMBERS[who] + " gave the same answer 3 times"
    trip = watched["tripped"]
    require(trip["why"] == why and trip["files"] == [] and trip["seq"] >= answers[-1]["seq"]
            and set(held) == {chat} and held[chat]["everywhere"] is False
            and held[chat]["at"] >= trip["ts"] and all(state["past"] for state in watched["states"]),
            "No matching local hold or trip record")
    notes = [e for e in log if e["text"].startswith("I stopped the AIs here, because they go round in circles")]
    require(len(notes) == 1 and notes[0]["sender"] == "consilium" and notes[0]["kind"] == "system"
            and notes[0]["seq"] > trip["seq"] and why in notes[0]["text"], "Missing or repeated stop note")
    return who


def verified_restart(chat, log, previous, watched, held, calls, stop):
    require(log[:len(previous)] == previous and watched["tripped"] == stop and chat not in held,
            "Earlier stop lost, tripped again or still on hold")
    more = log[len(previous):]
    require(not any("I stopped the AIs here" in r["text"] for r in more), "Stale stop note")
    question, *answers = [r for r in more if r["kind"] == "message"]
    require(question["sender"] == "human" and question["text"] == RESUME
            and set(question["to"]) == set(MEMBERS) and watched["since"] == question["seq"]
            and len(calls) == len(answers) == len(MEMBERS)
            and set(a["sender"] for a in answers) == set(MEMBERS)
            and not watched["states"][-1]["past"]
            and all(r["conversation"] == chat and not r.get("via") for r in more),
            "New question did not reset the count for both participants")
    for answer, (who, turn, ballot, total, _) in zip(answers, calls):
        validate_ballot(ballot)
        require(answer["sender"] == who and answer["text"] == ballot and turn == 1
                and answer["usage"]["total_tokens"] == total and total > 0,
                "Missing fresh model output")
