"""Cross-check the installed Council's two-turn vote against actual CPU inference."""
import re

from discussion_evidence import MEMBERS, validate_ballot
from evolution_evidence import require

ASK = ("Recommend a palette and column count for an activity summary on a narrow display. "
       "Pick a blue, green, amber or red palette and one to nine columns.")
STEP = "Consensus, step 2 of 2."
VOTE = re.compile(r"VOTE: ([012])\nWHY: [a-zA-Z]{1,16}(?: [a-zA-Z]{1,16}){0,11}\.")


def vote(text):
    found = VOTE.fullmatch(text)
    require(found, "Missing or ambiguous ballot")
    return int(found[1])


def check_request(who, prompt, calls, voting):
    require(who in MEMBERS and ASK in prompt, "Unexpected question or participant")
    start = 2 if voting else 0
    require(start <= len(calls) < start + 2 and not any(rec[0] == who for rec in calls[start:]),
            "Repeated call or wrong phase")
    require((STEP in prompt) == voting, "Wrong turn in model request")
    if voting:
        for sender, text, _ in calls[:2]:
            label = MEMBERS[sender] + (" (you)" if sender == who else "")
            require("[" + label + "] " + text in prompt, "A voter did not receive both original answers")
        require(all(f"{i}. the answer of {name}" in prompt for i, name in enumerate(MEMBERS.values(), 1)),
                "Missing numbered choices")


def verify(chat, log, state, calls, first=None):
    finished = first is not None
    require(state["presets"] == {chat: "consensus"} and
            set(state["rounds"]) == (set() if finished else {chat}) and
            len(state["over"]) == int(finished), "Unexpected active or finished round")
    record = state["over"][0] if finished else state["rounds"][chat]
    require(record["id"] and record["what"] == "consensus" and record["conversation"] == chat
            and record["agents"] == list(MEMBERS) and record["auditor"] is None
            and record["phase"] == ("over" if finished else "first"), "Wrong round")
    require(len({event["id"] for event in log}) == len(log) and all(
        e["seq"] == i and e["conversation"] == chat and not e.get("via") and not e.get("source_event")
        and not e.get("requests") and (e["kind"] == "message" or
        (e["kind"] == "seen" and e["sender"] in MEMBERS and not e["text"] and not e.get("usage")
         and not e.get("to") and not e.get("trigger")) or
        (e["kind"] == "system" and e["sender"] == "consilium"))
        for i, e in enumerate(log, 1)), "Missing, non-local or out-of-order journal")
    question, *answers = [e for e in log if e["kind"] == "message"]
    require(question["sender"] == "human" and question["text"] == ASK and question["to"] == list(MEMBERS)
            and len(calls) == len(answers) == (4 if finished else 2), "Wrong question or reply count")
    # Parallel requests may be journalled in either order by the two native tasks.
    for offset in range(0, len(calls), 2):
        observed = {sender: (answer, total) for sender, answer, total in calls[offset:offset+2]}
        pair = answers[offset:offset+2]
        require(set(observed) == set(MEMBERS) == {e["sender"] for e in pair}, "Wrong sender set")
        for event in pair:
            text, total = observed[event["sender"]]
            require(event["text"] == text and event["usage"]["total_tokens"] == total and total > 0,
                    "Journal does not match inference")
            (vote if offset else validate_ballot)(text)
    # The installed engine records which new messages each participant
    # received. It excludes the participant's own answer from these receipts.
    for who in MEMBERS:
        receipts = [e for e in log if e["kind"] == "seen" and e["sender"] == who]
        mine = [e for e in answers if e["sender"] == who]
        expected = [question]
        if finished:
            expected.append(next(e for e in answers[:2] if e["sender"] != who))
        require(len(receipts) == len(expected) and all(
            receipt.get("seen") == [source["id"]] and source["seq"] < receipt["seq"] < answer["seq"]
            for receipt, source, answer in zip(receipts, expected, mine)),
            "Missing or mismatched prompt receipt")
    steps = [e for e in log if e["text"].startswith(STEP)]
    notes = [e for e in log if e["text"].startswith(("Consensus:", "No consensus:"))]
    if not finished:
        require(not steps and not notes and not record["items"] and record["agreed"] is None
                and not record["ended"] and record["after"] < question["seq"], "Round advanced without desktop")
        return record["id"], list(log)
    round_id, prior = first
    require(log[:len(prior)] == prior and record["id"] == round_id,
            "Round identity or earlier replies changed on restart")
    require(len(steps) == len(notes) == 1 and steps[0]["to"] == list(MEMBERS)
            and steps[0]["seq"] < answers[2]["seq"] < answers[3]["seq"] < notes[0]["seq"]
            and notes[0]["sender"] == steps[0]["sender"] == "consilium", "Missing or duplicated vote step")
    # council_rounds::step saves the last sequence before hand_back appends
    # the vote request. Only passive local notes may follow the CLI snapshot
    # before that boundary. In particular, no vote receipt can precede the request.
    boundary = steps[0]["seq"] - 1
    require(record["after"] == boundary >= len(prior) and all(
        e["kind"] == "system" and not e.get("to") and not e.get("usage") and not e.get("trigger")
        for e in log[len(prior):boundary]), "Invalid vote boundary or unexpected activity before voting")
    votes = [vote(event["text"]) for event in answers[2:]]
    expected = [dict(number=i, by=who, text="", points=votes.count(i)) for i, who in enumerate(MEMBERS, 1)]
    winner = next((item["by"] for item in expected if item["points"] > len(MEMBERS) // 2), None)
    summary = (f"Consensus: all 2 name {MEMBERS[winner]}'s answer." if winner else
               "No consensus: no answer has more than half of the votes. The choice is yours.")
    require(record["items"] == expected and record["agreed"] is bool(winner)
            and record["ended"] == notes[0]["text"] == summary, "Tally, verdict or final note is wrong")
    return votes, summary
