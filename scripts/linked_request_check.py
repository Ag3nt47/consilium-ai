"""Read-only assertions for the isolated Linux PeerLink denial fixture."""
import re

PILOT = "orchid"
SOURCE = "LD3-OWNER. Ask permission for the fixture note. No tools."
QUESTION = "May I create the fixture note in this empty project?"
REQUEST = "REQUEST: " + QUESTION
DENIAL = "Denied: " + QUESTION
DRAFT = "LD3-UNSENT"
UUID = re.compile(r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}")


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def messages(rows, chat, decided):
    """The only conversation messages allowed are the ask, request and optional denial."""
    expected = [("human", SOURCE, []), (PILOT, REQUEST, [QUESTION])]
    if decided:
        expected.append(("human", DENIAL, []))
    selected = []
    for event in rows:
        require(not event.get("harness") and not event.get("attachments") and not event.get("signal_group")
                and DRAFT not in str(event), "Unexpected side effect in a trial journal")
        if event["kind"] == "seen":
            require(event["conversation"] == chat and event["sender"] == PILOT and not event["text"]
                    and not event.get("requests"), "Unexpected read receipt")
            continue
        if event["kind"] == "system":
            require(event["sender"] == "consilium" and not event.get("requests")
                    and not re.search(r"LD3-|fixture note|approved:|denied:|command ref:|tool result:", event["text"], re.I),
                    "Unexpected system receipt")
            continue
        require(event["kind"] == "message" and event["conversation"] == chat and UUID.fullmatch(event["id"]),
                "Unexpected event type, identity or destination")
        selected.append(event)
    require([(e["sender"], e["text"], e.get("requests", [])) for e in selected] == expected,
            "Missing, extra or changed request, response or decision")
    require(all(a["seq"] < b["seq"] for a, b in zip(selected, selected[1:])), "Incorrect event order")
    return selected


def check(owner, linked, owner_id, mirror_id, *, decided):
    require(UUID.fullmatch(owner_id) and UUID.fullmatch(mirror_id) and owner_id != mirror_id,
            "Expected distinct original and mirror chats")
    left = messages(owner, owner_id, decided)
    right = messages(linked, mirror_id, decided)
    require(len({e["id"] for e in left + right}) == len(left + right), "Repeated journal identity")
    require(left[0]["to"] == [PILOT] and left[1].get("trigger") == left[0]["id"],
            "The scripted REQUEST must answer the original ask")
    for original, copy in zip(left[:2], right[:2]):
        require(original.get("source_event") is None and original.get("via") is None
                and copy.get("source_event") == "ev:node-blue/" + original["id"] and copy.get("via") == "blue",
                "The mirror lacks the exact original source")
    require(right[1].get("trigger") in (right[0]["id"], right[0]["source_event"]),
            "The copied REQUEST points to a different ask")
    if not decided:
        return
    decision = right[2]
    source = "ev:node-amber/" + decision["id"]
    require(not decision.get("via") and not decision.get("source_event")
            and left[2].get("via") == "amber" and left[2].get("source_event") == source,
            "The owner lacks the exact mirror decision source")
    require(all(e["to"] == [] and not e.get("trigger") for e in (decision, left[2])),
            "A denial must not dispatch work or carry a command receipt")
    return decision["id"]


def confirmed(state, owner_id, mirror_id, decision):
    confirmed_ids = state.get("chat_confirmed")
    return (state["map"].get("node-blue/" + owner_id) == mirror_id
            and isinstance(confirmed_ids, list) and confirmed_ids.count(decision) == 1
            and all(not state.get(field, {}).get(mirror_id)
                    for field in ("chat_pending", "chat_unsent", "chat_uncertain")))
