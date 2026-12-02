import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { posix } from "node:path";
import vm from "node:vm";

const source = readFileSync(new URL("../scripts/stage-update.mjs", import.meta.url), "utf8");
const start = source.indexOf('\nif (OS === "darwin") {');
assert.ok(start >= 0, "the platform publication branch must exist");
const program = source.slice(start);

function fixture({ force = false, publish = () => {} } = {}) {
  const build = { version: "2.0.0", number: 1000, commit: "aaaaaaaaaaaa" };
  const calls = [];
  const data = "/profiles/Profile with spaces";
  const release = "/build/release";
  const app = posix.join(release, "bundle", "macos", "Consilium.app");
  const forbidden = () => { throw new Error("JavaScript must not publish a Mac bundle or stamp"); };
  const context = {
    OS: "darwin", DATA: data, RELEASE: release, UPDATE: posix.join(data, "update"),
    STAMP: posix.join(data, "update", "BUILD.json"), BUILD: build, VERSION: build.version,
    JSON, join: posix.join, process: { env: force ? { CONSILIUM_FORCE_STAGE: "1" } : {} },
    build: () => calls.push("build"), fresh: () => true,
    signStably: () => calls.push("sign"), label: () => "fixture build", console: { log() {} },
    fail: (message) => { throw new Error(message); },
    renameSync: forbidden, rmSync: forbidden, writeFileSync: forbidden,
    execFileSync: (executable, args) => {
      calls.push("native publication");
      assert.equal(executable, posix.join(app, "Contents", "MacOS", "consilium"));
      assert.deepEqual(Array.from(args), [
        "--publish-macos-stage", data, app, JSON.stringify(build), force ? "1" : "0",
      ]);
      return publish(build);
    },
  };
  return { run: () => vm.runInNewContext(program, context), calls };
}

test("a later release publication cannot be paired with the source script's old stamp", () => {
  const published = new Map();
  const scenario = fixture({ publish: (build) => {
    published.set("binary", "source A");
    published.set("stamp", build);
    // A native release can legally publish after the source worker returns. The old script
    // wrote A's BUILD.json after this point, incorrectly labelling the new release binary B.
    published.set("binary", "release B");
    published.delete("stamp");
  } });
  scenario.run();
  assert.deepEqual(scenario.calls, ["build", "sign", "native publication"]);
  assert.equal(published.get("binary"), "release B");
  assert.equal(published.has("stamp"), false);
});

test("a newer stage arriving during compilation is left to the leased native check", () => {
  const published = { binary: "newer B", stamp: { number: 1100 } };
  const scenario = fixture({ publish: () => {
    throw new Error("a newer stage arrived while the source build was prepared");
  } });
  assert.throws(scenario.run, /newer stage arrived/);
  assert.deepEqual(scenario.calls, ["build", "sign", "native publication"]);
  assert.deepEqual(published, { binary: "newer B", stamp: { number: 1100 } });
});

test("the explicit source force flag reaches the native publication transaction", () => {
  const scenario = fixture({ force: true });
  scenario.run();
  assert.deepEqual(scenario.calls, ["build", "sign", "native publication"]);
});
