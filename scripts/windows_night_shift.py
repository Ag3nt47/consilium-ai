"""Installed Night Shift on an empty hosted Windows machine, with two CPU providers.

The installed scheduler serializes an all-local council. Both loopback providers
therefore use the custom API tier with fresh per-process markers. Their grammars
exercise delivery and review routing, not reasoning quality or hosted accounts.
"""
import ctypes
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import threading
import time
import uuid
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

TITLES = ("Aster stamp", "Birch stamp")
MEMBERS = ("nightcoder", "nightreader")
OUTPUTS = ("stamp.txt", "birch.txt")
GOALS = ["The job has its own stamp", "The command succeeded"]
LESSONS = ("Aster owns stamp.txt.", "Keep stamp.txt for Aster.")
REVIEW = ("One stamp is present.\nREVIEW: pass", "The stamp matches the job.\nREVIEW: pass")
CONFLICT = "It changes files that other work has: stamp.txt (“Aster stamp” has it)"
PRIVATE = "The other project uses indigo."
CHECK = "node stamp.cjs check"
# First create two conflicting new files. The retry moves only its own copy.
PROGRAM = r"""const fs = require("node:fs");
const assert = require("node:assert/strict");
const action = process.argv[2];
const read = f => fs.readFileSync(f, "utf8");
if (action === "check") {
  const files = ["stamp.txt", "birch.txt"].filter(f => fs.existsSync(f));
  assert.equal(files.length, 1);
  const prefix = files[0] === "stamp.txt" ? "(ASTER|BIRCH)" : "BIRCH";
  assert.match(read(files[0]), new RegExp("^" + prefix + "-[12]\\n$"));
} else if (action === "move") {
  assert.match(read("stamp.txt"), /^BIRCH-[12]\n$/);
  assert.ok(!fs.existsSync("birch.txt"));
  fs.renameSync("stamp.txt", "birch.txt");
} else {
  assert.match(action, /^(ASTER|BIRCH)-[12]$/);
  fs.writeFileSync("stamp.txt", action + "\n", {flag: "wx"});
}
console.log("Verified " + action);
"""


def check(value, message):
    if not value:
        raise RuntimeError(message)


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def lines(path):
    return [json.loads(s) for s in path.read_text(encoding="utf-8").splitlines() if s]


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def runtime(root):
    def fetch(name, url, limit, sha):
        dest = root / name
        subprocess.run(["curl.exe", "--proto", "=https", "--proto-redir", "=https", "-fsSL",
                        "--retry", "3", "--max-time", "180", "--max-filesize", str(limit),
                        url, "-o", str(dest)], check=True, timeout=265)
        check(digest(dest) == sha, "Wrong " + name)
        print("Verified", name, dest.stat().st_size, sha)
        return dest

    archive = fetch("llama.zip", "https://github.com/ggml-org/llama.cpp/releases/download/b12621/"
                    "llama-b12621-bin-win-cpu-x64.zip", 32000000,
                    "015a0fb80b5a0883db5b9ba499af0f7dc70c17085b065d64bc748b3fa4f97829")
    with zipfile.ZipFile(archive) as bundle:
        bundle.extractall(root)
    binary, = root.rglob("llama-completion.exe")
    fetch("nightcoder.gguf", "https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF/resolve/"
          "ebb2015119c907b064c512bf053e945850b5875f/qwen2.5-coder-0.5b-instruct-q4_k_m.gguf", 491400064,
          "1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32")
    fetch("nightreader.gguf", "https://huggingface.co/bartowski/SmolLM2-360M-Instruct-GGUF/resolve/"
          "56e32585e089f5cb84f0e4f8d64e8319332ea9a3/SmolLM2-360M-Instruct-Q4_K_M.gguf", 270590880,
          "2fa3f013dcdd7b99f9b237717fa0b12d75bbb89984cc1274be1471a465bac9c2")
    return binary


def generate(binary, root, env, member, question, allowed):
    check(member in MEMBERS and 0 < len(question) < 3200 and "<|" not in question, "Bad inference scope")
    grammar = "root ::= " + " | ".join(json.dumps(s) for s in allowed) + "\n"
    prompt = ("<|im_start|>system\nFollow the job and return one permitted reply.<|im_end|>\n"
              "<|im_start|>user\n" + question + "<|im_end|>\n<|im_start|>assistant\n")
    cmd = [binary, "--model", root / (member + ".gguf"), "--offline", "--no-conversation",
           "--no-display-prompt", "--simple-io", "--color", "off", "--no-escape", "--log-verbosity", "1",
           "-ngl", "0", "-t", "2", "-n", "128", "-c", "2048", "--temp", "0", "--seed", "42",
           "--grammar", grammar, "--prompt", prompt]
    result = subprocess.run(cmd, cwd=root, env=env, capture_output=True, timeout=90)
    check(result.returncode == 0, "Model process failed")
    text = result.stdout.decode().replace("\r\n", "\n").rstrip()
    answer, end, rest = text.rpartition(" [end of text]")
    check(end and not rest and answer in allowed, "Incomplete or unapproved generation")
    return answer


def commands(index, retry):
    args = ["move", "move --confirm"] if retry else [("ASTER" if index == 0 else "BIRCH") + suffix for suffix in ("-1", "-2")]
    return ["node stamp.cjs " + arg for arg in args]


def boxes(index, retry):
    return ["```powershell\n" + command + "\n```" for command in commands(index, retry)]


def proofs(index, command, retry):
    intro = ["LESSON: " + s for s in LESSONS] if index == 0 else ["Stamp checked.", "Stamp created."]
    return [f"{s}\nMISSION: done\nPROOF 1: file {OUTPUTS[retry]}\nPROOF 2: command {command}" for s in intro]


def branch(job):
    return "consilium/night-" + job["id"][:8]


def lock_held(path):
    """Compete for one byte in the actual Git lease file without writing to it."""
    import msvcrt
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    with path.open("r+b") as stream:
        handle = ctypes.c_void_p(msvcrt.get_osfhandle(stream.fileno()))
        if kernel.LockFile(handle, 0, 0, 1, 0):
            check(kernel.UnlockFile(handle, 0, 0, 1, 0), "Could not release probe")
            return False
        check(ctypes.get_last_error() == 33, "Probe failed without ERROR_LOCK_VIOLATION")
        return True


def verify_job(index, job, missions, events, calls):
    """Match each generated reply to its dispatch and the app's own durable proofs."""
    who, critic = MEMBERS[index], MEMBERS[1 - index]
    check(job["title"] == TITLES[index] and job["state"] == "ready" and job["tries"] == index
          and job["reviewer"] == critic and job["by"] == who and job["who"] == [who]
          and job["review"] == dict(by=critic, passed=True, said="") and job["why"] is None
          and job["files"] == 1 and job["names"] == [OUTPUTS[index]], "Wrong owner, review or delivery")
    check(all(e["conversation"] == job["conversation"] and e["kind"] in {"message", "system", "seen"}
              and not e.get("requests") and not e.get("via") and not e.get("source_event") for e in events), "Unexpected journal event")
    check([e["seq"] for e in events] == list(range(1, len(events) + 1)) and
          len({e["id"] for e in events}) == len(events), "Duplicated or reordered journal")
    rows = [e for e in events if e["kind"] == "message"]
    check(len(missions) == index + 1 and len(rows) == 4 * len(missions) + 1
          and job["mission"] == missions[-1]["id"] and len(calls) == 2 * len(missions) + 1,
          "Unexpected mission or reply count")
    reports = [e for e in events if e["sender"] == "consilium" and e["text"].startswith("Mission report: finished")]
    check(len(reports) == len(missions), "Missing mission report")
    for attempt, mission in enumerate(missions):
        request, edit, receipt, done = rows[4 * attempt:4 * attempt + 4]
        check([e["sender"] for e in (request, edit, receipt, done)] == ["human", who, "human", who]
              and request["to"] == receipt["to"] == [who] and request["text"].startswith("MISSION: " + mission["goal"])
              and [e["trigger"] for e in (edit, receipt, done)] == [request["id"], edit["id"], receipt["id"]]
              and mission["started_seq"] < request["seq"] < edit["seq"] < receipt["seq"] < done["seq"]
              and done["seq"] == mission["reviewed"] < reports[attempt]["seq"] <= job["review_from"],
              "Broken request or command provenance")
        check(edit["text"] == calls[attempt, "work"] and edit["text"] in boxes(index, attempt),
              "Wrong or unapproved command")
        code = edit["text"].splitlines()[1]
        check("(exit 0, succeeded" in receipt["text"].splitlines()[0]
              and receipt["text"].endswith("(command ref " + edit["id"] + "#0)")
              and done["text"] == calls[attempt, "proof"] and done["text"] in proofs(index, code, attempt),
              "Wrong receipt or proof reply")
        report = mission["report"]
        check(mission["state"] == "finished" and mission["tries"] == 1 and mission["workspace"] == job["copy"]
              and mission["before"] and mission["after"] and mission["done_when"] == GOALS
              and report["by"] == who and report["commands"] == 1 and not report["commands_failed"]
              and report["gaps"] == [] and re.search(r"`node stamp\.cjs check`(?:, `[^`]+`)* passed", report["checks"])
              and report["conditions"] == [
                  dict(text=GOALS[0], proof=dict(kind="file", path=OUTPUTS[attempt], changed=True)),
                  dict(text=GOALS[1], proof=dict(kind="command", command=code))], "Missing native project check or proofs")
    invitation, = [e for e in events if e["sender"] == "consilium" and e["text"].startswith("Night shift review: ")]
    review = rows[-1]
    check(job["review_from"] < invitation["seq"] < review["seq"] and invitation["to"] == [critic]
          and review["sender"] == critic and review["trigger"] == invitation["id"]
          and review["text"] == calls[index, "review"] and review["text"] in REVIEW,
          "Review does not answer the fresh request")
    clashes = [e for e in events if e["sender"] == "consilium" and e["text"].startswith("Check these file claims")]
    check(len(clashes) == index, "Wrong collision count")
    if index:
        check("stamp.txt, which “Aster stamp” changed first" in clashes[0]["text"]
              and clashes[0]["seq"] < rows[4]["seq"] and CONFLICT in missions[1]["goal"]
              and "Leave their files alone" in missions[0]["goal"]
              and "“Aster stamp”: stamp.txt" in missions[1]["goal"], "No collision and retry handoff")


def git(folder, *args):
    return subprocess.run(["git", "-C", folder, *args], check=True, capture_output=True,
                          encoding="utf-8", timeout=18).stdout.strip()


def setup_project(project):
    project.mkdir()
    git(project, "init", "-q", "-b", "main")
    git(project, "config", "user.name", "Night trial")
    git(project, "config", "user.email", "night@localhost")
    git(project, "config", "core.autocrlf", "false")
    (project / ".consilium").mkdir()
    (project / ".consilium/checks.txt").write_bytes((CHECK + "\n").encode())
    (project / "stamp.cjs").write_bytes(PROGRAM.encode())
    (project / ".gitattributes").write_bytes(b"* text eol=lf\n")
    git(project, "add", ".")
    git(project, "commit", "-qm", "Initial stamps project")
    (project / "manual.txt").write_bytes(b"Keep this staged.\n")
    git(project, "add", "manual.txt")
    return git(project, "rev-parse", "HEAD"), git(project, "write-tree")


def check_delivery(project, base, staged, jobs, stamps):
    check(git(project, "rev-parse", "HEAD") == base and git(project, "branch", "--show-current") == "main"
          and git(project, "write-tree") == staged and git(project, "status", "--porcelain") == "A  manual.txt"
          and (project / "manual.txt").read_bytes() == b"Keep this staged.\n"
          and not git(project, "remote"), "Primary project was changed")
    check(set(git(project, "branch", "--format=%(refname:short)").splitlines()) ==
          {"main", *(branch(job) for job in jobs)}, "Unexpected branches")
    for i, job in enumerate(jobs):
        tip = git(project, "rev-parse", branch(job))
        check(job["commit"] == tip and job["base"] == base
              and git(project, "rev-list", "--count", base + ".." + tip) == str(i + 1)
              and git(project, "rev-parse", tip + "~" + str(i + 1)) == base
              and git(project, "diff", "--name-only", base, tip) == OUTPUTS[i]
              and git(project, "show", tip + ":" + OUTPUTS[i]) == stamps[i], "Unexpected branch content")
        if i:
            check(git(project, "show", tip + "^:stamp.txt") == stamps[i], "Missing rejected change")


def window(pid):
    api = ctypes.windll.user32
    found = []

    @ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)
    def visit(hwnd, _):
        owner, handle = ctypes.c_ulong(), ctypes.c_void_p(hwnd)
        api.GetWindowThreadProcessId(handle, ctypes.byref(owner))
        if owner.value == pid and api.IsWindowVisible(handle) and not api.IsIconic(handle):
            label = ctypes.create_unicode_buffer(128)
            api.GetWindowTextW(handle, label, len(label))
            if label.value == "Consilium":
                found.append(hwnd)
        return 1

    api.EnumWindows(visit, None)
    check(len(found) <= 1, "Ambiguous Consilium window")
    return found[0] if found else None


def trial(root):
    exe = Path(os.environ["LOCALAPPDATA"], "Consilium", "consilium.exe")
    original = os.environ["NIGHT_EXE_SHA256"]
    check(digest(exe) == original, "Installed executable changed")
    print("Installed Consilium 0.6.28 SHA256", original)
    binary = runtime(root)
    profile, project = root / "profile", root / "project"
    profile.mkdir()
    base, staged = setup_project(project)
    chats, saved = profile / "conversations", profile / "night-shift.json"
    lessons = profile / "night-lessons.jsonl"
    prefix = (json.dumps(dict(job="Unrelated", project=str(root / "other"), text=PRIVATE, at=1)) + "\n").encode()
    lessons.write_bytes(prefix)
    env = {k: v for k, v in os.environ.items() if k.upper() in {
        "PATH", "PATHEXT", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "PROGRAMDATA", "PROGRAMFILES",
        "PROGRAMFILES(X86)", "COMSPEC", "TEMP", "TMP", "SYSTEMROOT", "WINDIR", "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE"}}
    env.update(CONSILIUM_DATA=str(profile), CONSILIUM_SKILLS_DIR=str(profile / "skills"),
               WEBVIEW2_USER_DATA_FOLDER=str(root / "webview"), NO_PROXY="127.0.0.1,localhost")

    def save(name, value):
        (profile / name).write_text(json.dumps(value), encoding="utf-8")

    config = dict(members=[], default_access="chat", live_replies=False, auto_continue=False,
                  auto_run_commands=False, auto_local_backup=False, auto_install_updates=False,
                  auto_update_agent_clis=False, auto_update_switchblade=False, super_harness=False)
    save("council.json", config)
    save("features.json", dict(file_claims=True))
    (profile / "last-version.txt").write_text("0.6.28", encoding="ascii")
    subprocess.run([exe, "new", "Stamps", "--folder", project], check=True, env=env, cwd=root,
                   stdout=subprocess.DEVNULL, timeout=40)
    meta, = [p for p in chats.glob("*.json") if re.fullmatch("[0-9a-f-]{36}", p.stem)]
    folder = read(meta)["workspace"]
    check(Path(folder).samefile(project), "Unexpected home project")
    now = int(time.time() * 1000)
    queue = [dict(id=str(uuid.uuid4()), title=title, project=folder, done_when=GOALS, source="you",
                  detail=f"@{MEMBERS[i]} Create a {title.split()[0]} stamp in stamp.txt. If rejected, move yours to birch.txt.",
                  state="waiting", added=now) for i, title in enumerate(TITLES)]
    # A full-day window makes the installed scheduler start the shift itself.
    save(saved.name, dict(home=meta.stem, project=folder, clock=0, jobs=queue,
                          settings={"on": True, "from": 0, "until": 0, "jobs": 2, "abreast": 2,
                                    "minutes": 10, "tokens": 100000, "finish": "keep", "commands": True}))
    calls, failures = [{}, {}], []
    keys = {member: uuid.uuid4().hex for member in MEMBERS}

    def respond(member, text):
        check(PRIVATE not in text, "Other project lesson escaped")
        review = "Night shift review: " in text
        i = MEMBERS.index(member)
        index = 1 - i if review else i
        jobs = read(saved)["jobs"]
        job = jobs[index]
        attempt = job["tries"]
        answers = calls[index]
        copy = profile / "night" / job["id"][:8] / project.name
        check(copy.samefile(job["copy"])
              and not git(copy, "remote") and not (copy / "manual.txt").exists(), "Unsafe job copy")
        title = TITLES[index]
        if review:
            phase = "review"
            header = "Night shift review: " + title
            check(header in text and f"git diff {base} HEAD" in text and job["state"] == "reviewing"
                  and job["reviewer"] == member and job["by"] != member and attempt == index,
                  "Premature or misdirected review")
            check(git(copy, "rev-parse", "HEAD") == job["commit"] and
                  git(copy, "diff", "--name-only", base, "HEAD") == OUTPUTS[index], "Wrong review tree")
            patch = git(copy, "diff", "--no-ext-diff", base, "HEAD")
            check("+" + answers[0, "work"].splitlines()[1].split()[-1] in patch, "Stamp missing from actual patch")
            question = text[text.index(header):][:450] + "\n" + patch
            choices = REVIEW
        else:
            check("MISSION: " + title in text and job["state"] == "working", "Missing actual mission")
            mission = read(profile / "missions" / (job["conversation"] + ".json"))[-1]
            goal = mission["goal"]
            check(goal.startswith(title) and PRIVATE not in goal, "Wrong project goal")
            question = goal
            if (attempt, "work") in answers:
                phase = "proof"
                code = answers[attempt, "work"].splitlines()[1]
                receipt, = [e for e in lines(chats / (job["conversation"] + ".jsonl"))
                            if e["seq"] > mission["started_seq"] and e["sender"] == "human"
                            and e["text"].startswith("Ran command from ")]
                check("exit 0, succeeded" in receipt["text"] and "Verified " + code.split()[2] in text,
                      "No actual command result")
                question += "\n" + code + "\n" + receipt["text"]
                choices = proofs(index, code, attempt)
            else:
                phase = "work"
                choices = boxes(index, attempt)
                if index and not attempt:
                    first = jobs[0]
                    check(first["state"] in ("working", "reviewing") and first["copy"] != job["copy"]
                          and first["conversation"] != job["conversation"] and Path(first["copy"]).is_dir()
                          and "Leave their files alone" in text and "Aster stamp" in text, "No concurrent jobs")
                    print("Observed separate concurrent copies and the first job in the second prompt")
                if attempt:
                    learned = calls[0][0, "proof"].splitlines()[0].removeprefix("LESSON: ")
                    check(index == 1 and learned in text and learned in goal and CONFLICT in goal and CONFLICT in text
                          and branch(job) not in git(project, "branch", "--list", branch(job))
                          and job["commit"] is None, "Collision escaped or handoff missing")
                    print("Observed refused conflict, prior lesson and retained retry")
        key = (attempt, phase)
        check(key not in answers, "Duplicated model turn")
        answers[key] = None
        reply = generate(binary, root, env, member, question, choices)
        answers[key] = reply
        print(member, title, attempt, phase, "reply SHA256", hashlib.sha256(reply.encode()).hexdigest())
        return reply

    def provider(member):
        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def send_json(self, value):
                data = json.dumps(value).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def valid(self, path):
                return self.path == path and self.headers.get("Authorization") == "Bearer " + keys[member]

            def do_GET(self):
                if self.valid("/v1/models"):
                    self.send_json(dict(data=[dict(id=member)]))
                else:
                    self.send_error(404)

            def do_POST(self):
                try:
                    self.connection.settimeout(6)
                    length = int(self.headers.get("Content-Length", 0))
                    check(self.valid("/v1/chat/completions") and 0 < length <= 1000000, "Unexpected endpoint")
                    body = json.loads(self.rfile.read(length))
                    check(body["model"] == member and not failures, "Unexpected model request")
                    answer = respond(member, "\n".join(m["content"] for m in body["messages"]))
                    self.send_json(dict(choices=[dict(message=dict(role="assistant", content=answer),
                                                      finish_reason="stop")]))
                except Exception as error:
                    failures.append(str(error) if isinstance(error, RuntimeError) else type(error).__name__)
                    self.send_error(400)
        return ThreadingHTTPServer(("127.0.0.1", 0), Handler)

    servers = [provider(member) for member in MEMBERS]
    for server in servers:
        threading.Thread(target=server.serve_forever, daemon=True).start()
    save("custom-ais.json", [dict(id=member, name=member, model=member, local=False,
                                  base_url=f"http://127.0.0.1:{server.server_port}/v1")
                             for server, member in zip(servers, MEMBERS)])
    save("api-keys.json", {member: dict(key=keys[member]) for member in MEMBERS})
    save("council.json", dict(config, members=MEMBERS))
    app = None
    try:
        app = subprocess.Popen([exe], cwd=root, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        started, handle, previous = time.monotonic(), None, None
        while True:
            check(app.poll() is None and time.monotonic() - started < 435, "Night Shift did not complete")
            if failures:
                raise RuntimeError("Provider failed: " + failures[0])
            if not handle:
                handle = window(app.pid)
                check(handle or time.monotonic() - started < 55, "No installed desktop window")
            state = read(saved)
            jobs = state["jobs"]
            summary = [(j["state"], j.get("tries", 0)) for j in jobs]
            if previous != summary:
                print("Night Shift", summary)
                previous = summary
            check(not any(j["state"] in ("needs_you", "set_aside") for j in jobs), "Unexpected held job")
            shift = state.get("shift")
            if shift and shift.get("ended") and any(e["text"].startswith("Night shift report:") for e in lines(meta.with_suffix(".jsonl"))):
                break
            time.sleep(0.4)
        check(shift["done"] == 2 and shift["set_aside"] == 0 and shift["why"] == "It did as many jobs as you allowed."
              and handle and window(app.pid) == handle, "Incomplete desktop shift")
        (common, claims), = read(profile / "file-claims.json").items()
        check(Path(common).samefile(project / ".git") and set(OUTPUTS) <= set(claims) <= {*OUTPUTS, "manual.txt"},
              "Wrong lock scope")
        if "manual.txt" in claims:
            check(claims["manual.txt"]["conversation"] == meta.stem, "Staged file assigned to a job")
        locks = []
        for index, filename in enumerate(OUTPUTS):
            claim = claims[filename]
            check(claim["conversation"] == jobs[index]["conversation"] and claim["folder"] == jobs[index]["copy"]
                  and not claim.get("lock_issue") and claim["told"] == ([jobs[1]["copy"]] if index == 0 else []),
                  "Wrong claim or contention")
            name = hashlib.sha256(b"consilium-file-claim-v1\0" + common.encode() + b"\0" + filename.encode()).hexdigest()[:32]
            locks.append(Path(common) / "consilium-file-locks" / name)
        check(all(lock_held(p) for p in locks), "Missing active file lock")
        check(ctypes.windll.user32.PostMessageW(ctypes.c_void_p(handle), 0x0010, 0, 0)
              and app.wait(timeout=25) == 0, "Desktop did not close normally")
        check(not any(lock_held(p) for p in locks), "Lock retained after exit")
        check(not failures and digest(exe) == original and read(saved)["jobs"] == jobs, "State or executable changed")
        for i, job in enumerate(jobs):
            chat = job["conversation"]
            check(job["id"] == queue[i]["id"] and not Path(job["copy"]).exists(), "Copy survived or job replaced")
            verify_job(i, job, read(profile / "missions" / (chat + ".json")), lines(chats / (chat + ".jsonl")), calls[i])
        check(not read(chats / "auto-run.json"), "Command grant survived the shift")
        learned = calls[0][0, "proof"].splitlines()[0].removeprefix("LESSON: ")
        prior, owner, conflict = lines(lessons)
        check(lessons.read_bytes().startswith(prefix) and prior["text"] == PRIVATE and owner["job"] == TITLES[0]
              and owner["text"] == learned and owner["project"] == conflict["project"] == folder
              and conflict["job"] == TITLES[1] and CONFLICT in conflict["text"], "Wrong lesson history")
        report, = [e for e in lines(meta.with_suffix(".jsonl")) if e["text"].startswith("Night shift report:")]
        check(report["sender"] == "consilium" and "2 done, 0 set aside" in report["text"]
              and all(branch(job) in report["text"] for job in jobs), "Wrong home report")
        check_delivery(project, base, staged, jobs, [c[0, "work"].splitlines()[1].split()[-1] for c in calls])
        print("Verified two providers, eight CPU replies, two parallel copies, one refused claim and retry,")
        print("three checked missions, two independent reviews, scoped lessons, two locks released, original project intact.")
    finally:
        for server in servers:
            server.shutdown()
            server.server_close()
        if app and app.poll() is None:
            app.terminate()
            app.wait(timeout=12)


if __name__ == "__main__":
    check(sys.platform == "win32" and os.environ.get("GITHUB_ACTIONS") == "true"
          and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
          and os.environ.get("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai", "Use the hosted Windows job")
    with tempfile.TemporaryDirectory(prefix="night-", dir=os.environ["RUNNER_TEMP"], ignore_cleanup_errors=True) as tmp:
        trial(Path(tmp).resolve())
