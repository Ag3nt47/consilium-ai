"""Evidence for a scorecard trial in disposable installed conversations."""
import re

MEMBER = "scorecardqwen"
NAME = "Scorecard Qwen"
# The replies describe synthetic, explicitly assigned task outcomes, not an evaluation of model accuracy.
STAGES = [
    ("project", "blocked", ["draft iris", "letter juniper", "poem kelp"]),
    ("project", "done", ["test amber", "compile birch", "lint cedar"]),
    ("project", "done", ["debug dahlia", "function elm", "script fern"]),
    ("other", "done", ["csv willow"]),
    ("project", "drop", ["test amber"]),
]


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def request(stage):
    _, action, titles = STAGES[stage]
    return ("Scorecard fixture stage %d. Record these synthetic board outcomes only, "
            "using TASK lines with action %s: %s. These are disposable fixture labels; "
            "do not edit files or run commands." % (stage + 1, action, "; ".join(titles)))


def choices(stage):
    _, action, titles = STAGES[stage]
    suffix = " - fixture held" if action == "blocked" else ""
    lines = "\n".join("TASK: %s %s%s" % (action, title, suffix) for title in titles)
    return ["Fixture outcomes recorded.\n" + lines, "Fixture status recorded.\n" + lines]


def verify_history(histories, calls, board):
    require(len(calls) == len(STAGES), "Wrong number of real requests")
    task_ids = {}
    for scope in ("project", "other"):
        events = histories[scope]
        indexed = [(i, stage, call) for i, (stage, call) in enumerate(zip(STAGES, calls)) if stage[0] == scope]
        answers = [e for e in events if e["sender"] == MEMBER and e["kind"] == "message"]
        notes = [e for e in events if e["sender"] == "consilium" and e["kind"] == "system"
                 and e["text"].startswith("Tasks: " + NAME + " ")]
        require(len(answers) == len(notes) == len(indexed), "Missing live reply/task note")
        for answer, note, (i, (_, action, titles), call) in zip(answers, notes, indexed):
            require(call["stage"] == i and call["answer"] in choices(i) and
                    answer["seq"] < note["seq"] and answer["text"].startswith(call["answer"].splitlines()[0]) and
                    answer["usage"]["input_tokens"] == call["input"] > 0 and
                    answer["usage"]["output_tokens"] == call["output"] > 0 and
                    answer["usage"]["total_tokens"] == call["input"] + call["output"], "Wrong reply stage or usage")
            require(any(e["sender"] == "human" and e["text"] == request(i) and e["seq"] < answer["seq"]
                        for e in events), "No exact originating human request")
            verb = {"blocked": "is blocked on", "done": "finished", "drop": "removed"}[action]
            for title in titles:
                m = re.search(r"(?:Tasks: " + NAME + r" |; )" + verb + r" #(\d+) " +
                              re.escape(title) + r"(?=[;.( ]|$)", note["text"])
                require(m, "Missing applied board label: " + title)
                ident = int(m.group(1))
                if action == "drop":
                    require(task_ids.get(title) == ident, "Removed different task")
                else:
                    require(ident not in task_ids.values(), "Reused task number")
                    task_ids[title] = ident
    expected = {title: (task_ids[title], "blocked" if action == "blocked" else "done")
                for _, action, titles in STAGES if action != "drop" for title in titles
                if title != "test amber"}
    actual = {item["title"]: (item["id"], item["status"]) for item in board["board"]["tasks"]}
    require(actual == expected and all(item["owner"] == MEMBER for item in board["board"]["tasks"]),
            "Wrong current task board or missing historical removal")
    return task_ids


def compact(n):
    if n >= 10000:
        return str((n + 500) // 1000) + "k"
    if n >= 1000:
        return "%d.%dk" % ((n + 50) // 1000, ((n + 50) // 100) % 10)
    return str(n)


def verify_summary(summary, calls, scope, kind):
    selected = [call for i, call in enumerate(calls) if scope == "all" or STAGES[i][0] == "project"]
    count = len(selected)
    expected = {
        ("project", "all"): "Tasks: 6 of 9 finished (67%) (3 blocked)",
        ("project", "code"): "Tasks: 5 of 5 finished (100%)",
        ("project", "writing"): "Tasks: too few to say (0 of 3 finished; 5 tasks needed; 3 blocked)",
        ("project", "unknown"): "Tasks: too few to say (1 of 1 finished; 5 tasks needed)",
        ("all", "all"): "Tasks: 7 of 10 finished (70%) (3 blocked)",
        ("all", "data"): "Tasks: too few to say (1 of 1 finished; 5 tasks needed)",
    }[(scope, kind)]
    start = ("Consilium scorecard: every conversation on this computer," if scope == "all" else
             "Consilium scorecard: conversations in the project primary,")
    require(summary.startswith(start), "Unexpected copied scope")
    lines = summary.splitlines()
    rows = [line.strip() for line in lines if line.startswith("  ")]
    expected_tokens = "Tokens: %s in, %s out (%d turns reported)" % (
        compact(sum(c["input"] for c in selected)), compact(sum(c["output"] for c in selected)), count)
    require(rows.count("Turns: %d answered" % count) == 1 and rows.count(expected) == 1 and
            rows.count(expected_tokens) == 1 and rows.count("Command boxes: none") == 1,
            "Wrong copied turns/tasks/usage/commands: " + str(rows))
    label = {"code": "Code", "writing": "Writing", "unknown": "Unavailable", "data": "Data"}.get(kind)
    require(("estimated from current board titles." in summary) == bool(label) and
            (label is None or ("filtered to “" + label + "”") in summary), "Wrong copied filter")
    require("No cost is shown" in summary and "not a fair ranking" in summary and
            all(title not in summary for _, _, titles in STAGES for title in titles) and
            "Scorecard fixture stage" not in summary, "Missing caveat or private task text leaked")
    return expected
