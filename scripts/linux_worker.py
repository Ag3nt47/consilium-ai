"""Installed worker recovery, including the real 3-minute watchdog. CLI replies are scripted."""
import json
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
import time
import uuid

from linux_preflight import BINARY, cmd, read, require, write
from worker_pilot import ANSWERS, STEPS, TITLE


def verify(started, paused, stalled, done, calls):
    require([c["step"] for c in calls] == [1, 2, 2, 3, 3] and
            [c["resumed"] for c in calls] == [False, True, True, True, False], "Duplicate or missing attempt")
    sid = started["session"]
    require(sid and all(c["session"] == sid for c in calls[:4]) and calls[4]["session"] != sid
            and done["session"] == calls[4]["session"], "Unexpected session reuse")
    for job, status in zip((started, paused, stalled, done), ("running", "paused", "queued", "done")):
        require(job["status"] == status and job["access"] == "read" and job["agent"] == "gpt"
                and job["stall_minutes"] == 3 and not job["after_restart"]
                and all(job[k] == started[k] for k in ("id", "title", "conversation", "folder", "created_at"))
                and [s["text"] for s in job["steps"]] == STEPS and job["steps"][0] == started["steps"][0],
                "Job identity, settings, phase or completed step changed")
    before, after = started["steps"][1], paused["steps"][1]
    require(not before["result"] and not after["result"] and before["counted"] == after["counted"] == 1
            and len(before["tries"]) == 1 and before["tries"][0]["end"] == "working"
            and after["tries"] == [{**before["tries"][0], "end": "cut_off"}]
            and paused["session"] == sid, "Missing interrupted warm attempt")
    lost = stalled["steps"][2]
    require(stalled["session"] is None and len(lost["tries"]) == 1 and lost["result"] is None
            and lost["counted"] == 1 and "no sign of life for 3 minutes" in stalled["note"]
            and stalled["steps"][1] == done["steps"][1], "Wrong stall checkpoint")
    hung = lost["tries"][0]
    require(hung["end"] == "stalled" and hung["warm"] and 180000 <= hung["took_ms"] < 240000
            and stalled["not_before"] >= hung["at"] + 190000
            and done["steps"][2]["tries"][1]["at"] >= stalled["not_before"]
            and 189 <= calls[4]["at"] - calls[3]["at"] < 250, "Missing watchdog or backoff")
    require([s["result"] for s in done["steps"]] == ANSWERS
            and [s["counted"] for s in done["steps"]] == [1, 1, 2]
            and done["steps"][1]["tries"][0] == after["tries"][0] and done["steps"][2]["tries"][0] == hung,
            "Wrong results or attempt counters")
    for step, warm, attempts in zip(done["steps"], (False, True, False), (1, 2, 2)):
        last = step["tries"][-1]
        require(len(step["tries"]) == attempts and last["end"] == "done" and last["warm"] is warm
                and 0 <= last["first_ms"] <= last["took_ms"], "Missing completed-step timing")


def run(base):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib

    root = base / "worker"
    root.mkdir()
    opts = {k: os.environ[k] for k in ("PATH", "LANG", "DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS")}
    for key, folder in (("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
                        ("XDG_CACHE_HOME", "cache"), ("XDG_RUNTIME_DIR", "runtime"), ("XDG_STATE_HOME", "state"),
                        ("TMPDIR", "tmp"), ("CONSILIUM_DATA", "profile")):
        (root / folder).mkdir()
        opts[key] = str(root / folder)
    data = root / "profile"
    opts.update(GDK_BACKEND="x11", GTK_USE_PORTAL="0", WEBKIT_DISABLE_COMPOSITING_MODE="1",
                WEBKIT_DISABLE_DMABUF_RENDERER="1", CONSILIUM_SKILLS_DIR=str(data / "skills"),
                LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="1")
    pilot = root / "home/.codex/bin/codex"
    pilot.parent.mkdir(parents=True)
    shutil.copyfile(Path(__file__).with_name("worker_pilot.py"), pilot)
    pilot.chmod(0o700)
    (root / "session").write_text(str(uuid.uuid4()))
    project = root / "project"
    project.mkdir()
    (project / "spring.txt").write_text("Iris Violet April\n")
    write(data / "council.json", dict(members=["gpt"], default_access="read", auto_install_updates=False,
          auto_update_agent_clis=False, auto_update_switchblade=False, auto_continue=False, auto_run_commands=False,
          auto_local_backup=False, live_replies=False, super_harness=False))
    write(data / "features.json", {"workers": True})
    cmd(BINARY, "new", "Spring fixture", "--folder", project, cwd=root, env=opts)
    cmd(BINARY, "say", "Spring checkpoint sample.", cwd=root, env=opts)
    journal, = (data / "conversations").glob("*.jsonl")
    require(read(journal.with_suffix(".json"))["workspace"] == str(project), "Wrong chat workspace")
    job = data / "workers" / (str(uuid.uuid4()) + ".json")
    job.parent.mkdir(exist_ok=True)
    receipt = job.with_suffix(".program")
    now = int(time.time() * 1000)
    write(job, dict(id=job.stem, conversation=journal.stem, title=TITLE, agent="gpt", access="read",
                    folder=str(project), status="queued", after_restart=False, stall_minutes=3,
                    created_at=now, since=now, steps=[{"text": text} for text in STEPS]))

    app = None
    Atspi.init()
    desktop = Atspi.get_desktop(0)
    context = GLib.MainContext.default()

    def wait(label, probe, seconds=45):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            require(app.poll() is None and not (root / "refused").exists(), "Desktop or pilot refused " + label)
            for _ in range(64):
                if not context.pending():
                    break
                context.iteration(False)
            try:
                result = probe()
                if result:
                    return result
            except (FileNotFoundError, GLib.Error, json.JSONDecodeError, subprocess.CalledProcessError):
                pass
            time.sleep(0.25)
        raise RuntimeError("Timed out waiting for " + label)

    def calls():
        return [read(p) for p in sorted(root.glob("call-*.json"))]

    def checkpoint(status, total):
        current = read(job)
        if current["status"] == status and len(calls()) == total:
            return current

    def children(part):
        for i in range(part.get_child_count()):
            child = part.get_child_at_index(i)
            if child:
                yield child

    def controls():
        stack = [p for p in children(desktop) if p.get_process_id() == app.pid]
        for _ in range(4500):
            if not stack:
                return
            part = stack.pop()
            yield part
            stack.extend(children(part))
        raise RuntimeError("Oversized accessibility tree")

    def norm(value):
        return "".join((value or "").casefold().split())

    def visible(*expected):
        labels = []
        for part in controls():
            labels.append(norm(part.get_name()))
            api = part.get_text_iface()
            if api:
                labels.append(norm(Atspi.Text.get_text(api, 0, -1)))
        return all(norm(word) in "".join(labels) for word in expected)

    def progress(count, *labels):
        # Meter.tsx hides the decorative span from the accessibility tree.
        # Verify the saved results and the panel's completed-step counts.
        # When WebKitGTK exposes a numeric meter, also check its value.
        current = read(job)
        if sum(step["result"] is not None for step in current["steps"]) != count:
            return False
        if not visible(TITLE, "Cold, whole step", "Warm, whole step", *labels):
            return False
        meters = [p.get_value_iface() for p in controls() if norm(p.get_name()) == "steps"]
        for meter in filter(None, meters):
            if meter.get_maximum_value() == 3 and meter.get_current_value() != count:
                return False
        print("Results", count, "of 3. Verified panel timing counts", *labels)
        return True

    def x(*args):
        return cmd("xdotool", *args)

    def owned():
        require(window.isdigit() and x("getactivewindow") == window and x("getwindowpid", window) == str(app.pid)
                and Path("/proc/%d/exe" % app.pid).resolve() == Path(BINARY), "Wrong desktop window")

    def press(pattern):
        def find():
            hits = [p for p in controls() if "button" in p.get_role_name()
                    and re.fullmatch(pattern, norm(p.get_name())) and p.get_state_set().contains(Atspi.StateType.ENABLED)]
            require(len(hits) <= 1, "Ambiguous button")
            return hits[0] if hits else None
        part = wait(pattern, find)
        owned()
        action = part.get_action_iface()
        require(action and action.get_n_actions() and action.do_action(0), "Inert control")
        print("Activated", pattern)

    def launch():
        nonlocal app, window
        app = subprocess.Popen([BINARY], cwd=root, env=opts, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        window = wait("window", lambda: x("search", "--all", "--onlyvisible", "--pid", str(app.pid),
                                          "--name", "^Consilium$"), 60)
        require(window.isdigit(), "Expected one window")
        x("windowactivate", "--sync", window)
        owned()
        wait("chat", lambda: visible("Chat Selection", "Spring checkpoint sample"), 60)

    def close():
        owned()
        x("key", "alt+F4")
        require(app.wait(timeout=25) == 0, "Abnormal desktop exit")

    def bound(index):
        actual = calls()[index]["pid"]
        record = read(receipt)
        require(record["owner"] == app.pid and record["pid"] == actual and record["generation"]
                and Path("/proc/%d" % actual).exists(), "Wrong worker launch")
        return Path("/proc/%d" % actual)

    window = ""
    try:
        launch()
        started = wait("warm second step", lambda: checkpoint("running", 2))
        interrupted = bound(1)
        require(started["steps"][0]["result"] == ANSWERS[0] and started["steps"][1]["tries"][0]["warm"],
                "Expected saved first step and a warm second step")
        print("First result saved. Closing the installed app during step 2.")
        close()
        require(not interrupted.exists(), "Worker survived the app")
        launch()
        paused = wait("restart hold", lambda: checkpoint("paused", 2))
        time.sleep(6)
        require(checkpoint("paused", 2) == paused and not receipt.exists(), "Automatic restart without consent")
        print("Restart held the unfinished work until panel confirmation.")
        owned()
        x("key", "ctrl+k")
        wait("palette", lambda: visible("New Conversation", "Control Room"))
        owned()
        x("type", "--delay", "25", "Workers")
        press("workers.*")
        wait("installed checkpoint", lambda: visible(TITLE, "Continue from step 2 of 3",
             "Continuing resets the attempt count", "reads only", "Go on"))
        press("goon")
        resumed = wait("resumed step and next run", lambda: checkpoint("running", 4))
        require(resumed["steps"][0] == started["steps"][0] and resumed["steps"][1]["result"] == ANSWERS[1]
                and resumed["steps"][2]["result"] is None, "Wrong resumed step")
        silent = bound(3)
        wait("stall countdown", lambda: progress(2, "s (1)", "after 3 minutes without one"))
        print("Worker resumed. Waiting for the real three-minute silence limit.")
        stalled = wait("stall and backoff", lambda: checkpoint("queued", 4), 230)
        require(not silent.exists() and not receipt.exists(), "A silent worker survived cancellation")
        print("Silent child exited. Stall recorded after", stalled["steps"][2]["tries"][0]["took_ms"], "ms")
        done = wait("cold retry", lambda: checkpoint("done", 5))
        verify(started, paused, stalled, done, calls())
        wait("completed panel", lambda: progress(3, "s (2)", "s (1)", "Remove from the list"))
        time.sleep(6)
        close()
        require(read(job) == done and not receipt.exists() and not (root / "refused").exists()
                and len(calls()) == 5, "Unexpected additional attempt")
        events = [json.loads(row) for row in journal.read_text().splitlines()]
        finished = [e for e in events if "finished the job" in e["text"]]
        require(len(finished) == 1 and finished[0]["sender"] == "consilium" and TITLE in finished[0]["text"]
                and ANSWERS[-1] in finished[0]["text"] and finished[0]["conversation"] == journal.stem,
                "Wrong completion note")
        require(list(project.iterdir()) == [project / "spring.txt"]
                and (project / "spring.txt").read_text() == "Iris Violet April\n", "Project changed")
        print("Verified 5 attempts, one warm resume and a cold retry after a stall. Final attempt times (ms)",
              [s["tries"][-1]["took_ms"] for s in done["steps"]], "Scripted CLI only.")
    except Exception:
        state = read(job)
        print("Worker status", state["status"], "calls", len(calls()), "end states",
              [[attempt["end"] for attempt in step.get("tries", [])] for step in state["steps"]])
        if (root / "refused").exists():
            print("Rejected by pilot", (root / "refused").read_text())
        if app and app.poll() is None:
            try:
                for part in controls():
                    api = part.get_text_iface()
                    text_hint = norm(Atspi.Text.get_text(api, 0, -1)) if api else ""
                    match = re.search("workers|goon|springledger|startthejob|cold,whole|stepsandresults|paused"
                                      "|after3minutes|chatselection|continuefromstep|newconversation",
                                      norm(part.get_name()) + text_hint)
                    if match:
                        print(part.get_role_name(), match.group(0))
            except GLib.Error:
                pass
        raise
    finally:
        if app and app.poll() is None:
            app.terminate()
            app.wait(timeout=10)
        Atspi.exit()


if __name__ == "__main__":
    base = Path(sys.argv[1]).resolve()
    env = os.environ
    require(env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and env.get("RUNNER_OS") == "Linux" and env.get("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai"
            and os.geteuid() != 0 and [name for _, name in socket.if_nameindex()] == ["lo"]
            and base.parent == Path(env["RUNNER_TEMP"]).resolve() and base.name.startswith("preflight-")
            and Path.home() == base / "home" and env.get("DISPLAY") and env.get("XAUTHORITY")
            and env.get("DBUS_SESSION_BUS_ADDRESS"), "Disposable loopback-only hosted runner required")
    require(re.search(r"window id # 0x[1-9a-f]", cmd("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
            and not re.search(r"0x[0-9a-f]+", cmd("xprop", "-root", "_NET_CLIENT_LIST")), "Expected clean Xvfb")
    os.umask(0o077)
    run(base)
