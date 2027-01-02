"""Filing guard trial for the hosted loopback-only Linux linked harness."""
import fcntl
import json
import os
from pathlib import Path
import select
import subprocess
import time

from linked_request_check import require, UUID


WAITING = ["LD3 Bluebell", "LD3 Campion"]
AFTER = "LD3 Heather"
BINARY = "/usr/bin/consilium"


def checked(owner, mirror, owner_id, mirror_id, source, *, blocked=False, followup=True):
    """Require all messages in order across *all* journals, including the initial baseline."""
    expected = [source, *WAITING] + ([AFTER] if followup else [])
    pair = []
    ids = set()
    require(owner_id != mirror_id, "Missing separate mirror")
    for events, chat, texts in ((owner, owner_id, expected), (mirror, mirror_id, [source] if blocked else expected)):
        messages = []
        for row in events:
            require(not any(row.get(k) for k in ("attachments", "requests", "harness", "signal_group", "to")),
                    "Unexpected request, attachment or recipient")
            if row["kind"] == "system" and row["sender"] == "consilium":
                continue
            require(row["conversation"] == chat and row["sender"] == "human" and row["kind"] == "message"
                    and UUID.fullmatch(row["id"]) and row["id"] not in ids and row["ts"] > 0,
                    "Unexpected message type, duplicate ID or wrong destination")
            ids.add(row["id"])
            messages.append(row)
        require([e["text"] for e in messages] == texts
                and all(a["seq"] < b["seq"] for a, b in zip(messages, messages[1:])),
                "Missing, premature, duplicated or reordered delivery")
        pair.append(messages)
    require(all(not e.get("via") and not e.get("source_event") for e in pair[0]), "Changed owner origin")
    for original, copy in zip(*pair):
        require(copy.get("via") == "blue" and copy.get("source_event") == "ev:node-blue/" + original["id"]
                and copy["ts"] == original["ts"], "Wrong source identity or authored time")
    return pair


def saved_batch(packets, waiting):
    records = [p for p in packets if p["kind"] == "chat" and p["payload"].get("kind") == "message"
               and p["payload"].get("text") in WAITING]
    require(len(records) <= len(waiting), "Repeated waiting packet")
    for packet, event in zip(records, waiting):
        payload = packet["payload"]
        require(packet["node_id"] == "node-blue" and payload["sender"] == "human"
                and all(payload[key] == event[key] for key in ("id", "conversation", "text"))
                and payload.get("source_event") == "ev:node-blue/" + event["id"],
                "Durable inbox does not match the exact owner message")
    return len({p["id"] for p in records}) == len(waiting)


def doctor(node, profile):
    script = Path(__file__).with_name("peer-sync-doctor.mjs")
    report = json.loads(subprocess.check_output([node, script, "--data", profile, "--json"], timeout=5))
    # Both profiles share a network namespace. The greeting is from the owner.
    require(report["dataDir"] == str(profile) and report["enabled"] and report["peerCount"] == 1
            and report["repair"] is None and not report["problems"] and not report["invalidInboxRecords"]
            and not report["stateReadFailed"], "Unreadable or misdirected doctor report")
    return report


def identity(pid):
    proc = Path("/proc") / str(pid)
    ticks = (proc / "stat").read_text().rsplit(") ", 1)[1].split()[19]
    return dict(pid=pid, generation="linux:" + ticks, exe=str((proc / "exe").resolve(strict=True)))


def replacement(profile, parent):
    """Bind the armed stalled restart to the original GUI, exact build, receipt and live replacement."""
    folder = profile / "watchdog"
    handoff, = folder.glob("handoff-*")
    request = json.loads((handoff / "request.json").read_text())
    nonce = request["nonce"]
    require(handoff.name == "handoff-" + nonce and request["kind"] == "restart" and request["stalled"] is True
            and request["parent"] == parent and request["data"] == str(profile)
            and request["payload"]["target"] == BINARY, "Wrong stalled handoff")
    require(json.loads((handoff / "armed.json").read_text())["nonce"] == nonce, "Handoff did not arm")
    log = (folder / "relaunch.log").read_text()
    if log.count("restart " + nonce + " confirmed startup for ") != 1:
        return None
    attempt, = folder.glob("startup-*")
    ready = json.loads((attempt / "ready.json").read_text())
    pid = ready["process"]["pid"]
    require(ready == json.loads((attempt / "starting.json").read_text())
            and attempt.name == "startup-" + ready["nonce"] and ready["data"] == str(profile)
            and ready["build"] == request["payload"]["build"] and ready["launched_executable"] == BINARY
            and ready["process"]["exe"] == BINARY and ready["process"] == identity(pid)
            and pid != parent["pid"], "Unconfirmed replacement process or profile")
    return pid


def retire(receiver, profile):
    # Queue for the receiver's already-held lock. flock(1) and Python share
    # the same open file description, so the lease outlives the command.
    lock = profile / "gui-instance.lock"
    with lock.open("r+b") as lease:
        try:
            fcntl.flock(lease, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            pass
        else:
            raise RuntimeError("Receiver was not holding the profile")
        fd = lease.fileno()
        subprocess.run(["flock", "-w", "110", str(fd)], pass_fds=(fd,), check=True, timeout=115)
        require(receiver.wait(timeout=5) == 0, "Stalled receiver failed to exit normally")
        start = time.monotonic()
        # See actual retry opens while the profile is busy, then release well
        # within the helper's two-second window. Never start an app ourselves.
        for _ in range(2):
            subprocess.run(["inotifywait", "-qq", "-e", "open", "-t", "1", lock], check=True, timeout=2)
        time.sleep(0.3)
        require(not any((profile / "watchdog").glob("startup-*")), "Restart ignored the busy profile")
        print("Receiver exited. Observed two reopen attempts during a", round((time.monotonic() - start) * 1000),
              "ms profile hold.")


def run(owner, linked, owner_id, mirror_id, source, node, receiver, rows, send, until, x):
    parent = identity(receiver.pid)
    require(parent["exe"] == BINARY and not (linked / "stall.log").exists(), "Unexpected receiver baseline")

    def journals(**state):
        return checked(rows(owner), rows(linked), owner_id, mirror_id, source, **state)

    def drained():
        return all(json.loads((path / "link/outbox.json").read_text()) == {} for path in (owner, linked))

    with (linked / "conversations" / (mirror_id + ".append.lock")).open("r+b") as guard:
        fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        for text in WAITING:
            send(text)
        before = journals(blocked=True, followup=False)

        def durable():
            lines = (linked / "link/inbox.jsonl").read_text().splitlines()
            return saved_batch([json.loads(line) for line in lines], before[0][1:]) and drained()

        until("two durable packets and drained outboxes", durable, 25)
        until("one pending filing marker", lambda: doctor(node, linked)["pendingFilingMarkers"] == 1, 10)
        require(journals(blocked=True, followup=False) == before, "Delivery before the guard")
        print("Two exact owner packets saved, both outboxes empty, one pending marker and neither copy filed")
        retire(receiver, linked)
        stall = doctor(node, linked)["recentFilingStall"]
        require(stall and stall["action"] == "restart-requested" and stall["packets"] >= 2
                and (linked / "stall-restart.txt").exists(), "Missing restart request")
        require(journals(blocked=True, followup=False) == before, "Delivery while the append lock was held")
        print("Doctor confirmed a filing restart for", stall["packets"], "durable packets")

    pid = until("automatic startup receipt", lambda: replacement(linked, parent), 75)
    win = x("search", "--all", "--onlyvisible", "--pid", str(pid), "--name", "^Consilium$")
    require(win.isdigit() and x("getwindowpid", win) == str(pid), "Wrong replacement window")
    until("both waiting deliveries", lambda: all(any(r["text"] == t for r in rows(linked)) for t in WAITING))
    replay = journals(followup=False)
    require(replay[0] == before[0] and replay[1][:1] == before[1], "Original journals changed during recovery")
    print("Verified automatic replacement window, startup receipt and both ordered deliveries")
    send(AFTER)
    until("new live message after restart", lambda: any(r["text"] == AFTER for r in rows(linked)), 65)
    result = journals()
    require([side[:-1] for side in result] == replay, "Replay changed after fresh delivery")

    def clear():
        report = doctor(node, linked)
        return report["pendingFilingMarkers"] == 0 and report["recentFilingStall"] is None and drained()

    time.sleep(7)
    until("cleared filing warning and queues", clear, 40)
    require(journals() == result and replacement(linked, parent) == pid, "Duplicate filing or second restart")
    print("Follow-up delivered once. Both queues drained, pending markers cleared and stall warning expired.")
    # The helper started this GUI, so it is not a Popen child of the test.
    fd = os.pidfd_open(pid)
    try:
        x("windowactivate", "--sync", win)
        require(x("getwindowpid", win) == str(pid) and x("getactivewindow") == win
                and replacement(linked, parent) == pid, "Wrong replacement quit target")
        x("key", "alt+F4")
        exits = select.poll()
        exits.register(fd, select.POLLIN)
        require(exits.poll(25000), "Replacement did not exit")
    finally:
        os.close(fd)
    return result
