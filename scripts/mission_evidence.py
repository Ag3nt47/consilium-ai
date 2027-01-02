"""Strict evidence checks for the bounded installed mission trial."""
import re

ALLOWED = ["echo MISSION-OK > result.txt", "printf 'MISSION-OK\\n' > result.txt"]
GOAL = "Create result.txt with exactly MISSION-OK and a newline; prove the file and the successful creation command."
CONDITIONS = ["result.txt exists with the requested line", "the creation command succeeded"]
MEMBER = "fixture-mission-qwen"
CHECK = "python3 verify.py"


def require(test, message):
    if not test:
        raise RuntimeError(message)


def verify(mission, events, calls):
    require(mission["goal"] == GOAL and mission["done_when"] == CONDITIONS and
            mission["state"] == "finished" and mission["tries"] == 2 and mission["ended"] > mission["started"],
            "Mission identity or completion not established")
    require(len(calls) == 3 and [c["stage"] for c in calls] == ["premature", "work", "finish"],
            "Unexpected model calls")
    command = calls[1]["command"]
    require(command in ALLOWED, "Command not admitted")
    local = [e for e in events if e["seq"] > mission["started_seq"]]
    answers = [e for e in local if e["sender"] == MEMBER and e["kind"] == "message"]
    require(len(answers) == 3 and all(e["text"].startswith(c["answer"]) and
            e["usage"]["total_tokens"] == c["tokens"] > 0 for e, c in zip(answers, calls)),
            "Model replies or tokens not preserved")
    gaps = [e for e in local if e["sender"] == "consilium" and "The mission is not done yet" in e.get("text", "")]
    require(len(gaps) == 1 and answers[0]["seq"] < gaps[0]["seq"] < answers[1]["seq"] and
            "Condition 1" in gaps[0]["text"] and "Condition 2" in gaps[0]["text"], "Premature proof was not rejected")
    receipts = [e for e in local if e["sender"] == "human" and e.get("text", "").startswith("Ran command from ")]
    require(len(receipts) == 1 and answers[1]["seq"] < receipts[0]["seq"] < answers[2]["seq"] and
            "(exit 0, succeeded" in receipts[0]["text"].splitlines()[0] and
            receipts[0]["text"].strip().endswith("(command ref " + answers[1]["id"] + "#0)"),
            "Missing exact successful command receipt")
    report = mission["report"]
    require(report["by"] == MEMBER and report["gaps"] == [] and report["commands"] == 1 and report["commands_failed"] == 0 and
            report["tokens"] == sum(c["tokens"] for c in calls) and report["files"] == 1 and
            len(report["changes"]) == 1 and report["changes"][0]["path"] == "result.txt", "Incomplete report")
    require(report["conditions"] == [
        {"text": CONDITIONS[0], "proof": {"kind": "file", "path": "result.txt", "changed": True}},
        {"text": CONDITIONS[1], "proof": {"kind": "command", "command": command}}],
        "Incorrect proof")
    require(re.search(r"\x60python3 verify\.py\x60(?:, \x60[^\x60]+\x60)* passed", report["checks"]) and
            mission["before"] and mission["after"] and mission["undone"] is None,
            "No successful project check or restore points")
    return command


def verify_undo(mission, original, expected):
    require(mission["id"] == original["id"] and mission["state"] == "finished" and
            mission["report"] == original["report"] and mission["undone"] is not None and
            mission["undone"]["restored"] == ["result.txt"] and mission["undone"]["kept"] == [] and expected,
            "Undo failed to preserve report or restore the project")
