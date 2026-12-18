"""Disposable PeerLink v1 heartbeat actor for Consilium cf246565 only."""

import argparse
import asyncio
import hashlib
import hmac
import json
import os
import secrets
import tempfile
import time
import uuid
from pathlib import Path

from cryptography.exceptions import InvalidTag
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305


MAX_PACKET = 1024 * 1024
MAX_WIRE = 2 * MAX_PACKET + 1024
FIELDS = ("version", "id", "node_id", "timestamp_ms", "kind", "seq", "payload", "payload_sha256")
KINDS = {"chat", "request_decision", "read_receipt", "activity", "project_state", "heartbeat", "acknowledgement"}
MODES = {"idle", "busy", "unknown", "missing", "stale", "silent", "disconnect", "stop"}


def now_ms():
    return time.time_ns() // 1_000_000


def compact(value, sort_keys=False):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), sort_keys=sort_keys,
                      allow_nan=False).encode("utf-8")


def canonical(value):
    # serde_json::Value uses sorted maps in the exact candidate's locked feature set.
    return json.loads(compact(value, sort_keys=True))


def mac(key, content):
    return hmac.new(key, content, hashlib.sha256).digest()


def packet(key, node, seq, kind, payload, *, stamp=None, packet_id=None):
    payload = canonical(payload)
    fields = {
        "version": 1, "id": packet_id or str(uuid.uuid4()), "node_id": node,
        "timestamp_ms": now_ms() if stamp is None else stamp, "kind": kind,
        "seq": seq, "payload": payload,
        "payload_sha256": hashlib.sha256(compact(payload)).hexdigest(),
    }
    return {**fields, "mac": mac(key, compact(fields)).hex()}


def verify_packet(value, node, key, *, clock=None):
    if not isinstance(value, dict) or set(value) != set(FIELDS) | {"mac"} or value["version"] != 1 or value["node_id"] != node:
        raise ValueError("unexpected peer or packet structure")
    if value["kind"] not in KINDS or type(value["seq"]) is not int or value["seq"] < 1:
        raise ValueError("invalid peer kind or sequence")
    uuid.UUID(value["id"])
    clock = now_ms() if clock is None else clock
    stamp = value["timestamp_ms"]
    if type(stamp) is not int or not clock - 300_000 <= stamp <= clock + 30_000:
        raise ValueError("invalid peer timestamp")
    fields = {field: value[field] for field in FIELDS}
    fields["payload"] = canonical(fields["payload"])
    payload_hash = hashlib.sha256(compact(fields["payload"])).hexdigest()
    if not hmac.compare_digest(payload_hash, fields["payload_sha256"]) or not hmac.compare_digest(
            mac(key, compact(fields)).hex(), value["mac"]):
        raise ValueError("peer MAC or payload hash mismatch")
    return value


def seal(value, key):
    node = value["node_id"]
    nonce = secrets.token_bytes(12)
    encryption_key = mac(key, b"consilium-link-seal-v1")
    ciphertext = ChaCha20Poly1305(encryption_key).encrypt(nonce, compact(value), node.encode("utf-8"))
    return {"t": "sealed", "from": node, "n": nonce.hex(), "c": ciphertext.hex()}


def unseal(wire, node, key):
    if not isinstance(wire, dict) or wire.get("t") != "sealed" or wire.get("from") != node:
        raise ValueError("unexpected authenticated peer")
    nonce, ciphertext = bytes.fromhex(wire["n"]), bytes.fromhex(wire["c"])
    if len(nonce) != 12 or len(ciphertext) > MAX_PACKET + 16:
        raise ValueError("invalid encrypted frame length")
    plain = ChaCha20Poly1305(mac(key, b"consilium-link-seal-v1")).decrypt(
        nonce, ciphertext, node.encode("utf-8"))
    return verify_packet(json.loads(plain), node, key)


async def write_wire(writer, value):
    writer.write(compact(value) + b"\n")
    await asyncio.wait_for(writer.drain(), 3)


async def read_wire(reader, timeout):
    line = await asyncio.wait_for(reader.readline(), timeout)
    if not line:
        raise EOFError()
    if len(line) > MAX_WIRE or not line.endswith(b"\n"):
        raise ValueError("invalid wire frame length")
    return json.loads(line)


class Fixture:
    def __init__(self, mode_reader, *, key=None, heartbeat_interval=1.0, log=True):
        self.key = key if key is not None else secrets.token_bytes(32)
        suffix = uuid.uuid4().hex[:12]
        self.candidate = "node-fixture-client-" + suffix
        self.peer = "node-fixture-peer-" + suffix
        self.endpoint = None
        self.seq = now_ms()
        self.mode_reader = mode_reader
        self.heartbeat_interval = heartbeat_interval
        self.log = log

    def mode(self):
        mode = self.mode_reader()
        return mode if mode in MODES else "unknown"

    def frame(self, kind, payload):
        self.seq += 1
        return seal(packet(self.key, self.peer, self.seq, kind, payload), self.key)

    def heartbeat(self, mode):
        # Never announce a real build, local computer, council, Signal or arbitrary route.
        body = {"ping": now_ms(), "signal": False, "active": 0, "working": [],
                "work_activities": [], "council": [], "read": {}}
        if mode == "stale":
            body.update(busy="idle", busy_age_ms=11_000)
        elif mode != "missing":
            body.update(busy=mode, busy_age_ms=0)
        return self.frame("heartbeat", body)

    async def handle(self, reader, writer):
        try:
            if writer.get_extra_info("peername")[0] != "127.0.0.1" or self.mode() in {"disconnect", "stop"}:
                return
            challenge = secrets.token_hex(16)
            await write_wire(writer, {"t": "challenge", "nonce": challenge})
            first = unseal(await read_wire(reader, 5), self.candidate, self.key)
            if first["kind"] != "heartbeat":
                return
            payload = first["payload"]
            if not isinstance(payload, dict):
                return
            probe = payload.get("route_probe")
            if isinstance(probe, dict):
                if probe.get("challenge") != challenge or not isinstance(probe.get("nonce"), str):
                    return
                response = {"route_probe_ack": probe["nonce"]}
                if probe.get("ai_status") is True:
                    response["ai_status"] = {"council": [], "read": {}}
                await write_wire(writer, self.frame("heartbeat", response))
                return
            hello = payload.get("hello")
            if not isinstance(hello, dict) or hello.get("challenge") != challenge or not isinstance(hello.get("nonce"), str):
                return
            await write_wire(writer, self.frame("heartbeat", {"hello": {
                "challenge": hello["nonce"], "nonce": secrets.token_hex(16),
                "name": "Synthetic fixture peer", "addrs": [self.endpoint],
            }}))
            if self.log:
                print("Authenticated synthetic candidate session", flush=True)
            next_beat = 0.0
            loop = asyncio.get_running_loop()
            while True:
                mode = self.mode()
                if mode in {"disconnect", "stop"}:
                    return
                if loop.time() >= next_beat:
                    if mode != "silent":
                        await write_wire(writer, self.heartbeat(mode))
                    next_beat = loop.time() + self.heartbeat_interval
                try:
                    incoming = await read_wire(reader, max(0.01, min(0.25, next_beat - loop.time())))
                except TimeoutError:
                    continue
                try:
                    received = unseal(incoming, self.candidate, self.key)
                except (ValueError, KeyError, TypeError, InvalidTag):
                    # Unused non-heartbeat payloads may include floats serialized differently by Rust.
                    # Never print, persist, forward, or act on any such data.
                    continue
                if mode != "silent" and received["kind"] not in {"heartbeat", "acknowledgement"}:
                    await write_wire(writer, self.frame("acknowledgement", {"ack": received["id"]}))
        except (EOFError, OSError, TimeoutError, ValueError, TypeError, KeyError, InvalidTag):
            pass
        finally:
            writer.close()
            try:
                await writer.wait_closed()
            except OSError:
                pass


def exclusive_json(path, content):
    with path.open("x", encoding="utf-8") as output:
        json.dump(content, output, indent=2)


def create_profile(run_dir, fixture):
    profile = run_dir / "profile"
    (profile / "link").mkdir(parents=True)
    (profile / "conversations").mkdir()
    exclusive_json(profile / "link" / "link.json", {
        "enabled": True, "node_id": fixture.candidate, "name": "Synthetic candidate",
        "peers": [{"node_id": fixture.peer, "name": "Synthetic fixture peer",
                   "key": fixture.key.hex(), "addrs": [fixture.endpoint]}],
    })
    exclusive_json(profile / "council.json", {
        "members": [], "auto_continue": False, "auto_run_commands": False,
        "auto_install_updates": False, "saved_grants": [], "reset_forecast": False,
    })
    exclusive_json(profile / "native-bluetooth.json", {"enabled": False})
    exclusive_json(profile / "conversations" / "network.tasks.json", {
        "version": 1, "id": "network-task-board-v1", "board": {"tasks": [], "next": 1},
        "imported_legacy": [], "legacy_migrated": True, "replica": str(uuid.uuid4()),
        "counter": 0, "next_floor": 0, "preferred_floor": 0, "records": {}, "tombstones": {},
    })
    return profile


async def serve():
    if (os.name != "nt" or os.environ.get("GITHUB_ACTIONS") != "true" or
            os.environ.get("RUNNER_OS") != "Windows" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted"):
        raise RuntimeError("Serving the candidate fixture requires a disposable GitHub Actions Windows runner.")
    appdata = os.environ.get("APPDATA")
    if not appdata:
        raise RuntimeError("Cannot establish the runner's global Signal configuration path.")
    messaging = Path(appdata) / "consilium" / "messaging.json"
    if messaging.exists() or messaging.is_symlink():
        raise RuntimeError("Global messaging configuration exists; do not launch the candidate on this runner.")

    root = Path(__file__).resolve().parent
    temp_roots = [Path(tempfile.gettempdir()).resolve()]
    if runner_temp := os.environ.get("RUNNER_TEMP"):
        temp_roots.append(Path(runner_temp).resolve())
    if not any(root.is_relative_to(temp_root) for temp_root in temp_roots):
        raise RuntimeError("The fixture must be run under a runner or system temp directory.")
    run_dir = root / ("run-" + uuid.uuid4().hex[:12])
    run_dir.mkdir()
    mode_file = run_dir / "mode.txt"
    mode_file.write_text("unknown\n", encoding="utf-8")

    def mode():
        try:
            return mode_file.read_text(encoding="utf-8-sig").strip().lower()
        except (OSError, UnicodeError):
            return "unknown"

    fixture = Fixture(mode)
    server = await asyncio.start_server(fixture.handle, "127.0.0.1", 0, limit=MAX_WIRE)
    port = server.sockets[0].getsockname()[1]
    if port <= 1024 or port == 8470:
        server.close()
        raise RuntimeError("Unexpected fixture port")
    fixture.endpoint = f"127.0.0.1:{port}"
    profile = create_profile(run_dir, fixture)
    webview = run_dir / "webview"
    webview.mkdir()
    print("READY " + json.dumps({"profile": str(profile), "webview": str(webview),
          "mode_file": str(mode_file), "endpoint": fixture.endpoint,
          "candidate": fixture.candidate, "peer": fixture.peer}), flush=True)
    async with server:
        while fixture.mode() != "stop":
            await asyncio.sleep(0.25)


async def self_test():
    # Exact Rust fixed_v1_packet_keeps_its_payload_hash_and_authentication_bytes vector.
    key = b"0123456789abcdef0123456789abcdef"
    stamp = 1_800_000_000_000
    vector = packet(key, "mac-host", 1, "chat", {"text": "hello"}, stamp=stamp,
                    packet_id="00112233-4455-6677-8899-aabbccddeeff")
    assert vector["payload_sha256"] == "cbbbdcd27692344de5dbab3abcaba413fb0f45307267de7081401576df1cb176"
    assert vector["mac"] == "90802943e04c4ca5e7e411e52cfef7c33ee6d9de6301867ddd5fb70551991858"
    verify_packet(vector, "mac-host", key, clock=stamp)
    print("PASS exact Rust v1 signature and payload hash vector")

    modes = ["idle"]
    fixture = Fixture(lambda: modes[0], key=key, heartbeat_interval=0.1, log=False)
    server = await asyncio.start_server(fixture.handle, "127.0.0.1", 0, limit=MAX_WIRE)
    port = server.sockets[0].getsockname()[1]
    fixture.endpoint = f"127.0.0.1:{port}"
    async with server:
        reader, writer = await asyncio.open_connection("127.0.0.1", port, limit=MAX_WIRE)
        challenge = await read_wire(reader, 2)
        mine = secrets.token_hex(16)
        await write_wire(writer, seal(packet(key, fixture.candidate, 1, "heartbeat", {"hello": {
            "challenge": challenge["nonce"], "nonce": mine, "name": "Synthetic test candidate", "addrs": [],
        }}), key))
        reply = unseal(await read_wire(reader, 2), fixture.peer, key)
        assert reply["payload"]["hello"]["challenge"] == mine
        for mode, expected in [("idle", ("idle", 0)), ("busy", ("busy", 0)),
                               ("unknown", ("unknown", 0)), ("stale", ("idle", 11_000)),
                               ("missing", (None, None))]:
            modes[0] = mode
            for _ in range(10):
                received = unseal(await read_wire(reader, 2), fixture.peer, key)["payload"]
                if (received.get("busy"), received.get("busy_age_ms")) == expected:
                    break
            else:
                raise AssertionError(f"Did not receive {mode}")
        modes[0] = "disconnect"
        await asyncio.wait_for(reader.read(), 2)
        writer.close()
        await writer.wait_closed()
    print("PASS loopback challenge, sealed authenticated heartbeats and disconnect")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--serve", action="store_true")
    action.add_argument("--self-test", action="store_true")
    options = parser.parse_args()
    asyncio.run(serve() if options.serve else self_test())
