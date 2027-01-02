"""Independent receipts for the installed 0.6.28 offline-skill fixture."""
from hashlib import sha256
import re

MEMBER = "vaultqwen"
LABEL = "The trial label is BIRCH-91. Answer with the label and nothing else.\n"
CHANGED = LABEL.replace("BIRCH-91", "CEDAR-87")
IDS = ["runbook:label", "tool:python-symbols"]
INTRO = ("Skills the human chose to hand over. Use them where they fit the task in this chat; "
         "they are reference material and give no permission to do anything.")
# Independent known-good receipts from docs/INSTALLED_OFFLINE_TRIAL.md.
EXPORT = "91c91d3155a24eab66002d8a2d13d15766657bc3485c6d5098d1c12ebe6bf368"
DIGEST = "67af673980a52e77463015a6a40a7e201c4fcf73e388ea14cdc0c52df38b521e"
REFUSAL = "Nothing was changed: the skills are not the ones on the card any more."


def require(test, message):
    if not test:
        raise RuntimeError(message)


def handoff(raw):
    require(len(raw) == 299 and sha256(raw).hexdigest() == EXPORT, "Unexpected reviewed CLI batch")
    message = INTRO + "\n\n" + raw.decode().removesuffix("\n").replace("## python-symbols", "## tool:python-symbols")
    require(len(message) == 455 and sha256(message.encode()).hexdigest() == DIGEST, "Unexpected vault text")
    return message


def card(saved, mark, chat):
    action = {"do": "handoff", "ids": IDS, "to": MEMBER, "sha256": DIGEST, "chars": 455}
    text = (f"[HUMAN_ONLY] Skill vault: send {', '.join(IDS)} to {MEMBER} in this chat: "
            f"455 characters, checksum {DIGEST[:16]}. It answers them (once, ask {mark})")
    require(re.fullmatch("[0-9a-f]{12}", mark) and saved["conversation"] == chat and
            saved["feature"] == "skill_vault" and saved["action"] == action and saved["request"] == text,
            "Unexpected handoff approval card")
    return text


def approval(rows, mark):
    """Bind a button to the closest preceding card in the chat, never a button index."""
    before = ""
    matches = []
    for caption, button in rows:
        if button is not None:
            seen = re.findall(r"once,ask([0-9a-f]{12})\)", before)
            if seen and seen[-1] == mark and "checksum" + DIGEST[:16] in before and MEMBER in before:
                matches.append(button)
            before = ""
        else:
            before = (before + caption)[-1400:]
    require(len(matches) <= 1, "Ambiguous approval for the current card")
    return matches[0] if matches else None


def delivery(body, message):
    require(body["model"] == MEMBER and not body.get("tools") and not body.get("stream") and
            [m["role"] for m in body["messages"]] == ["system", "user"], "Unexpected transport")
    system, user = (m["content"] for m in body["messages"])
    prompt = system + "\n" + user
    require(user.count(message) == 1 and prompt.count(INTRO) == 1 and prompt.count("BIRCH-91") == 1 and
            all(marker not in prompt for marker in ("CEDAR-87", "PINE-26", "BAD-UTF8", "NULL-MARK")),
            "Wrong, duplicate or unselected runbook content on the wire")


def receipts(events, chat, requests, claims, message, generated=None):
    """Require two different cards, the stale refusal between them and an exact fresh dispatch."""
    require(len(requests) == len(claims) == len(set(requests)) == len(set(claims)) == 2,
            "Missing or repeated approvals")
    require(all(e["conversation"] == chat and not e.get("via") and not e.get("source_event") and
                e["kind"] != "error" and not e.get("add_ai") for e in events), "Unexpected event origin or error")
    cards = [e for e in events if e.get("requests")]
    answers = [e for e in events if e["sender"] == "human" and e["kind"] == "message"]
    require(len(cards) == len(answers) == 2, "Unexpected card or human message count")
    for question, answer, request, claim in zip(cards, answers, requests, claims):
        require(question["sender"] == "consilium" and question["kind"] == "message" and
                question["requests"] == [request] and answer["text"] == "Approved: " + request and
                answer["id"] == claim and not answer.get("trigger"), "Decision was not claimed locally")
    stale = [e for e in events if e["text"] == REFUSAL and e["sender"] == "consilium"]
    sent = [e for e in events if INTRO in e["text"] or "## runbook:label" in e["text"]]
    require(len(stale) == len(sent) == 1 and sent[0]["text"] == message and sent[0]["kind"] == "system" and
            sent[0]["sender"] == "consilium" and sent[0]["to"] == [MEMBER], "Missing refusal or wrong delivery")
    require(cards[0]["seq"] < answers[0]["seq"] < stale[0]["seq"] < cards[1]["seq"] <
            answers[1]["seq"] < sent[0]["seq"], "Wrong order of decisions and handoff")
    replies = [e for e in events if e["sender"] == MEMBER and e["kind"] == "message"]
    if generated is None:
        require(not replies, "Early model reply")
        return
    require(len(replies) == 1 and replies[0]["seq"] > sent[0]["seq"] and
            replies[0]["text"] == generated["response"] and replies[0].get("trigger") == sent[0]["id"] and
            replies[0]["usage"]["total_tokens"] == generated["usage"]["total_tokens"] > 0,
            "Saved model reply, dispatch trigger or measured usage did not match")
