import assert from "node:assert/strict";
import { resolve } from "node:path";
import test from "node:test";
import {
  chooseCdpTarget,
  exerciseLocalPreferences,
  exerciseWarnings,
  fallbackFixtureSettings,
  fixtureSettings,
  parseArguments,
  processFixtureSettings,
  sparseLength,
  verifyLocalPreferencesAfterRestart,
} from "../scripts/windows-candidate-ui-smoke.mjs";

test("native acceptance requires exact provenance and an explicit supported case", () => {
  const exe = resolve("Consilium.exe");
  const receipt = resolve("receipt.json");
  const candidate = "a".repeat(40);
  const args = ["--exe", exe, "--candidate-commit", candidate, "--receipt", receipt, "--case", "low-memory"];
  assert.deepEqual(parseArguments(args), { exe, commit: candidate, receipt, testCase: "low-memory" });
  assert.equal(parseArguments([...args.slice(0, -1), "process-inventory"]).testCase, "process-inventory");
  assert.throws(() => parseArguments([...args, "--case", "local-fallback"]), /Expected/);
  assert.throws(() => parseArguments(args.slice(0, -2)), /Unknown native UI/);
  assert.throws(() => parseArguments(["--exe", "relative.exe", ...args.slice(2)]), /absolute/);
  assert.throws(() => parseArguments([...args.slice(0, 3), "abc", ...args.slice(4)]), /full candidate SHA/);
});

test("fixture settings isolate the three preference cards and the single nonmember warning card", () => {
  const endpoint = "http://127.0.0.1:49152/v1";
  const launcher = resolve("inert.cmd");
  const lowMemory = fixtureSettings(endpoint, launcher);
  assert.deepEqual(lowMemory.council.members, []);
  assert.deepEqual(lowMemory.council.local_joined, ["memoryfixture"]);
  assert.equal(lowMemory.customAis[0].launcher, launcher);
  const fallback = fallbackFixtureSettings(endpoint);
  assert.deepEqual(fallback.council.members, ["fixturecoder", "fixturebackupone", "fixturebackuptwo"]);
  assert.deepEqual(fallback.council.members, fallback.council.local_joined);
  for (const fixture of [lowMemory, fallback]) {
    for (const flag of ["auto_continue", "auto_install_updates", "auto_run_commands"]) {
      assert.equal(fixture.council[flag], false);
    }
    assert(fixture.customAis.every((ai) => ai.local && ai.host === "local" && ai.base_url === endpoint));
  }
  assert(fallback.customAis.every((ai) => !ai.launcher));
  const gib = 1024 ** 3;
  for (const ram of [16, 32, 64].map((n) => n * gib)) assert(sparseLength(ram) > ram);
});

test("the process view fixture starts no Council workers or local models", () => {
  const fixture = processFixtureSettings();
  assert.deepEqual(fixture.customAis, []);
  assert.deepEqual(fixture.council.members, []);
  assert.deepEqual(fixture.council.local_joined, []);
  for (const flag of ["auto_continue", "auto_install_updates", "auto_run_commands"]) {
    assert.equal(fixture.council[flag], false);
  }
});

test("CDP selects only the loopback Tauri page on the designated port", () => {
  const target = {
    type: "page",
    url: "http://tauri.localhost/",
    webSocketDebuggerUrl: "ws://127.0.0.1:49152/devtools/page/fixture",
  };
  assert.equal(chooseCdpTarget([target], 49152), target.webSocketDebuggerUrl);
  for (const other of [
    { ...target, type: "service_worker" },
    { ...target, url: "http://localhost/" },
    { ...target, webSocketDebuggerUrl: "ws://127.0.0.1:49153/devtools/page/fixture" },
    { ...target, webSocketDebuggerUrl: "ws://192.168.0.10:49152/devtools/page/fixture" },
  ]) assert.equal(chooseCdpTarget([other], 49152), undefined);
  assert.throws(() => chooseCdpTarget([target, target], 49152), /More than one/);
});

test("warning harness drives Escape, Cancel and backdrop and never approves a start", async () => {
  const events = [];
  let focus = "Add";
  let attempt = 0;
  let panel = "";
  let open = false;
  const dismiss = () => { open = false; focus = "Turn On"; };
  const ui = {
    until: async () => {},
    async click(selector) {
      if (selector.includes("Add an AI or device")) {
        panel = "choose";
      } else if (selector === ".add-choice") {
        assert.equal(panel, "choose");
        panel = "ai";
      } else if (selector.includes("Turn On Memory fixture")) {
        assert.equal(panel, "ai");
        assert(!open);
        open = true;
        focus = "Cancel";
        attempt++;
        events.push("open");
      } else {
        assert(selector.includes(".btn:not(.primary)"), "Unexpected or approving click");
        assert(open);
        events.push("cancel");
        dismiss();
      }
    },
    async evaluate(expression) {
      if (expression.includes("document.activeElement")) return focus;
      assert(open);
      return "Start Memory fixture with low memory? Memory fixture needs about 30.0 GB of free memory and 4.0 GB is free.";
    },
    async key(key, shift) {
      if (key === "Tab") {
        assert(open);
        focus = focus === "Cancel" ? "Start anyway" : "Cancel";
        events.push(shift ? "shift-tab" : "tab");
      } else if (open) {
        assert.equal(key, "Escape");
        events.push("escape-warning");
        dismiss();
      } else {
        assert.equal(panel, "ai");
        panel = "";
        focus = "Add";
        events.push("escape-parent");
      }
    },
    async clickBackdrop() { assert(open); events.push("backdrop"); dismiss(); },
  };
  const results = await exerciseWarnings(ui, async (number) => {
    assert.equal(number, attempt);
    assert(!open);
    assert.equal(panel, "ai");
    assert.equal(focus, "Turn On");
  });
  assert.deepEqual(results.map((result) => result.method), ["Escape", "Cancel", "backdrop"]);
  assert.deepEqual(events, ["open", "tab", "tab", "shift-tab", "shift-tab", "escape-warning",
    "open", "cancel", "open", "backdrop", "escape-parent"]);
  assert.equal(panel, "");
});

test("fallback harness stars a non-first worker, reorders backups, and verifies reopened and restarted preferences", async () => {
  const initial = ["Fixture coder", "Fixture backup one", "Fixture backup two"];
  const ids = ["fixturecoder", "fixturebackupone", "fixturebackuptwo"];
  const saved = { favorite: null, order: [] };
  const events = [];
  function mockUi() {
    let shown = false;
    const rows = () => {
      const ordered = [...new Set([saved.favorite, ...saved.order, ...ids].filter(Boolean))];
      return ordered.map((id, index) => ({
        name: initial[ids.indexOf(id)], rank: index + 1, favorite: id === saved.favorite, state: "Off",
      }));
    };
    return {
      until: async () => {},
      async click(selector) {
        if (selector === ".local-ai-preferences-trigger") {
          assert(!shown);
          shown = true;
          events.push("open");
          return;
        }
        assert(shown);
        if (selector.includes("Favorite Fixture backup two")) {
          saved.favorite = ids[2];
          events.push("star");
        } else if (selector.includes("Move Fixture backup one up")) {
          assert.equal(saved.favorite, ids[2]);
          saved.order = [ids[2], ids[1], ids[0]];
          events.push("reorder");
        } else {
          assert(selector.includes(".btn.primary"));
          shown = false;
          events.push("close");
        }
      },
      async evaluate() {
        assert(shown);
        return rows();
      },
    };
  }
  const assertSaved = async (favorite, order) => assert.deepEqual(saved, { favorite, order });
  const results = await exerciseLocalPreferences(mockUi(), assertSaved);
  const restarted = await verifyLocalPreferencesAfterRestart(mockUi(), assertSaved);
  assert.deepEqual(results.initial.map((row) => row.name), initial);
  assert.deepEqual(results.starred.map((row) => row.name), [initial[2], initial[0], initial[1]]);
  assert.deepEqual(results.reordered, results.reopened);
  assert.deepEqual(results.reopened, restarted);
  assert.deepEqual(events, ["open", "star", "reorder", "close", "open", "close", "open", "close"]);
});
