"""Run only on a fresh, offline hosted machine. The installed desktop owns every check and retry."""
from dataclasses import dataclass
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import sys
from threading import Thread
import time


BINARY = "/usr/bin/consilium"
PILOT = "orchid"
BAD = '{"color": '
GOOD = '{"color": "violet"}\n'
REPAIR = "fix the cause of exactly this"
FILE = "paint.json"


@dataclass(frozen=True)
class Case:
    label: str
    tries: int
    tokens: int | None
    returns: int
    stop: str = ""
    auto: bool = True

    @property
    def rules(self):
        return {"tries": self.tries, "tokens": self.tokens}

    @property
    def outcomes(self):
        if not self.auto:
            return []
        return ["sent_back"] * self.returns + ["gave_up" if self.stop else "passed"]


CASES = [
    Case("disabled", 5, None, 0, auto=False),
    Case("zero", 0, None, 0, "not sent back, because you set no tries"),
    Case("budget", 5, 26, 1, "26 tokens were used for this request and you set 26"),
    Case("repair", 2, None, 1),
    Case("limit", 5, None, 5, "sent back 5 times, as you set"),
]


def require(ok, why):
    if not ok:
        raise RuntimeError(why)


def verify(case, chat, question, rows, state, replies):
    """Compare the real call sequence, turn provenance, diagnostics and on-disk retry count."""
    require(len(replies) == 1 + case.returns, "Unexpected provider call count")
    require(state["rules"] == case.rules and not state.get("waiting"), "Pending checks or changed rules")
    reports = state.get("results", [])
    require([r["outcome"] for r in reports] == case.outcomes, "Wrong outcomes")
    for r in reports:
        require(r["conversation"] == chat and r["agent"] == PILOT, "Wrong report owner")
        if r["outcome"] == "passed":
            require("file-check" in r["checks"] and not r["evidence"], "Repair lacks a file check")
        else:
            require(r["checks"] == ["file-check"] and FILE in r["evidence"]
                    and "not valid JSON" in r["evidence"] and len(r["evidence"]) <= 700,
                    "Missing or unbounded diagnostic")
    require(len({r["id"] for r in rows}) == len(rows) and all(
        r["id"] and r["conversation"] == chat and r["seq"] == i
        and r["kind"] in ("message", "seen", "system") for i, r in enumerate(rows, 1)),
        "Unexpected journal entry")
    messages = [r for r in rows if r["kind"] == "message"]
    ask = messages[0]
    require(len(messages) == 1 + len(replies) and ask["sender"] == "human" and ask["text"] == question
            and ask["to"] == [PILOT], "Wrong initial dispatch or extra message")
    stamp = {chat: {"request": ask["seq"], "times": case.returns}} if case.returns else {}
    require(state.get("sent", {}) == stamp, "Wrong persisted retry count")
    notes = [r for r in rows if r["kind"] == "system" and r["text"].startswith("Consilium ran the project's checks")]
    require(len(notes) == case.returns + bool(case.stop), "Unexpected check notes")
    for i, answer in enumerate(messages[1:]):
        trigger = notes[i - 1] if i else ask
        require(answer.get("trigger") == trigger["id"] and answer["seq"] > trigger["seq"]
                and answer["sender"] == PILOT and answer["text"] == replies[i]
                and answer["usage"]["total_tokens"] == 13, "Unmatched reply or usage")
        if i < len(notes):
            note = notes[i]
            require(note["sender"] == "consilium" and note["seq"] > answer["seq"]
                    and reports[i]["evidence"] in note["text"], "Unmatched check evidence")
            if i < case.returns:
                require(note["to"] == [PILOT] and REPAIR in note["text"], "Unmatched repair recipient")
            else:
                require(note["to"] == [] and case.stop in note["text"] and REPAIR not in note["text"],
                        "Wrong stop reason or further dispatch")


def read(path):
    return json.loads(path.read_text())


def write(path, obj):
    with path.open("x") as out:
        json.dump(obj, out)


def cmd(*args, **kwargs):
    return subprocess.check_output(args, timeout=30, text=True, stderr=subprocess.PIPE, **kwargs).strip()


def trial(base, case):
    print("Starting", case.label)
    root = base / case.label
    root.mkdir()
    opts = {k: os.environ[k] for k in ("PATH", "LANG", "DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS")}
    for name, folder in (("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
                         ("XDG_CACHE_HOME", "cache"), ("XDG_RUNTIME_DIR", "runtime"), ("XDG_STATE_HOME", "state"),
                         ("TMPDIR", "tmp"), ("CONSILIUM_DATA", "profile")):
        (root / folder).mkdir()
        opts[name] = str(root / folder)
    data = root / "profile"
    opts.update(GDK_BACKEND="x11", GTK_USE_PORTAL="0", WEBKIT_DISABLE_COMPOSITING_MODE="1",
                WEBKIT_DISABLE_DMABUF_RENDERER="1", CONSILIUM_SKILLS_DIR=str(data / "skills"),
                LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="1")
    project = root / "project"
    project.mkdir()
    target = project / FILE

    def git(*args):
        return cmd("git", "-c", "user.name=Trial", "-c", "user.email=trial@example.com", *args, cwd=project, env=opts)

    git("init", "-q")
    (project / "base.txt").write_text("violet\n")
    git("add", "base.txt")
    git("commit", "-qm", "Base")
    head = git("rev-parse", "HEAD")
    ticket = secrets.token_hex(16)
    question = "Add a color setting. Trial " + secrets.token_hex(6)
    replies, rejected = [], []

    class Fixture(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def respond(self, obj):
            body = json.dumps(obj).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            if self.path == "/v1/models":
                self.respond({"data": [{"id": PILOT}]})
            else:
                self.send_error(404)

        def do_POST(self):
            try:
                size = int(self.headers.get("Content-Length", 0))
                require(0 < size <= 500000 and self.path == "/v1/chat/completions"
                        and self.headers.get("Authorization") == "Bearer " + ticket, "Unexpected HTTP request")
                body = json.loads(self.rfile.read(size))
                prompt = "\n".join(m["content"] for m in body["messages"])
                require(body["model"] == PILOT and question in prompt and not body.get("stream"), "Wrong context")
                require(len(replies) <= case.returns, "Excess dispatch")
                if not replies:
                    require(REPAIR not in prompt, "Premature repair")
                    with target.open("x") as out:
                        out.write(BAD)
                else:
                    require(REPAIR in prompt and FILE in prompt and "not valid JSON" in prompt
                            and target.read_text() == BAD, "No matching repair instruction")
                    if case.label == "repair":
                        target.write_text(GOOD)
                # File writes are scripted. No text returned here can run a command.
                replies.append("Orchid response " + str(len(replies) + 1) + ".")
                self.respond({"model": PILOT, "choices": [{"index": 0, "finish_reason": "stop",
                              "message": {"role": "assistant", "content": replies[-1]}}],
                              "usage": {"prompt_tokens": 12, "completion_tokens": 1, "total_tokens": 13}})
            except Exception as error:
                rejected.append(type(error).__name__)
                print("Fixture refused a request", str(error) if isinstance(error, RuntimeError) else type(error).__name__)
                self.send_error(400)

    server = HTTPServer(("127.0.0.1", 0), Fixture)
    Thread(target=server.serve_forever, daemon=True).start()
    app = None
    try:
        write(data / "custom-ais.json", [dict(id=PILOT, model=PILOT, name="Orchid", local=False,
                                              base_url="http://127.0.0.1:%d/v1" % server.server_port)])
        write(data / "api-keys.json", {PILOT: {"key": ticket}})
        write(data / "council.json", dict(members=[PILOT], default_access="edit", auto_install_updates=False,
              auto_update_agent_clis=False, auto_update_switchblade=False, auto_continue=False,
              auto_run_commands=False, auto_local_backup=False, live_replies=False, super_harness=False))
        write(data / "features.json", {"cloud_preflight": True})
        report = data / "preflight.json"
        write(report, {"rules": case.rules})
        cmd(BINARY, "new", "Violet", "--folder", project, cwd=root, env=opts)
        chats = data / "conversations"
        meta, = [p for p in chats.glob("*.json") if re.fullmatch("[0-9a-f-]{36}", p.stem)]
        chat = meta.stem
        require(read(meta)["workspace"] == str(project), "Unexpected project")
        if case.auto:
            write(chats / "auto-run.json", [chat])

        def journal():
            return [json.loads(line) for line in meta.with_suffix(".jsonl").read_text().splitlines()]

        # The CLI uses the same turn hook. It never starts the desktop scheduler.
        cmd(BINARY, "ask", question, "-c", chat, cwd=root, env=opts)
        queued = read(report)
        answer, = [r for r in journal() if r["sender"] == PILOT and r["kind"] == "message"]
        pending = {chat: {"agent": PILOT, "seq": answer["seq"]}} if case.auto else {}
        require(queued.get("waiting", {}) == pending and not queued.get("sent") and not queued.get("results")
                and len(replies) == 1 and not rejected and target.read_text() == BAD, "Incorrect CLI checkpoint")
        print("Installed CLI queued", len(pending), "checks after one turn")
        app = subprocess.Popen([BINARY], env=opts, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

        def wait(label, probe, seconds=70):
            deadline = time.monotonic() + seconds
            while time.monotonic() < deadline:
                require(app.poll() is None and not rejected, "Desktop exited or request rejected")
                try:
                    value = probe()
                    if value:
                        return value
                except (subprocess.CalledProcessError, json.JSONDecodeError):
                    pass
                time.sleep(0.2)
            print("Calls", len(replies), "outcomes", [r["outcome"] for r in read(report).get("results", [])])
            raise RuntimeError("Timed out waiting for " + label)

        win = wait("desktop", lambda: cmd("xdotool", "search", "--all", "--onlyvisible", "--pid",
                                           str(app.pid), "--name", "^Consilium$"))
        require(win.isdigit() and Path("/proc/%d/exe" % app.pid).resolve() == Path(BINARY)
                and cmd("xdotool", "getwindowpid", win) == str(app.pid), "Wrong desktop")
        if case.auto:
            wait("terminal report", lambda: len(read(report).get("results", [])) >= len(case.outcomes))
        time.sleep(7)  # More than two further scheduler periods, including the disabled control.
        require(app.poll() is None and not rejected, "Unexpected process or pilot activity")
        verify(case, chat, question, journal(), read(report), replies)
        cmd("xdotool", "windowactivate", "--sync", win)
        require(cmd("xdotool", "getactivewindow") == win and cmd("xdotool", "getwindowpid", win) == str(app.pid),
                "Lost desktop focus")
        cmd("xdotool", "key", "alt+F4")
        require(app.wait(timeout=25) == 0 and not rejected, "Failed to close cleanly")
        verify(case, chat, question, journal(), read(report), replies)
        require(git("rev-parse", "HEAD") == head and git("status", "--porcelain") == "?? " + FILE
                and target.read_text() == (GOOD if case.label == "repair" else BAD), "Unexpected project change")
        print(case.label, "passed. Calls", len(replies), "outcomes", case.outcomes, "stop", case.stop or "none")
    finally:
        if app and app.poll() is None:
            app.terminate()
            app.wait(timeout=10)
        server.shutdown()
        server.server_close()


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
    for item in CASES:
        trial(base, item)
