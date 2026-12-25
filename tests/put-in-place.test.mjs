import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { npmCall } from "../scripts/offline-update.mjs";
import { putInPlace } from "../scripts/put-in-place.mjs";

const root = fileURLToPath(new URL("..", import.meta.url));
const read = (name) => readFileSync(join(root, name), "utf8");

function fixture({ staged = true } = {}) {
  const home = mkdtempSync(join(tmpdir(), "consilium-stage-"));
  const at = { home, made: join(home, "next.tmp"), place: join(home, "next"), stamp: join(home, "BUILD.json") };
  const build = (folder, name) => { mkdirSync(folder); writeFileSync(join(folder, "VERSION"), name); };
  build(at.made, "new");
  if (staged) { build(at.place, "old"); writeFileSync(at.stamp, "old"); }
  return {
    ...at, build,
    now: () => [existsSync(at.place) ? readFileSync(join(at.place, "VERSION"), "utf8") : null, existsSync(at.stamp) ? readFileSync(at.stamp, "utf8") : null],
    put: (rename) => putInPlace(at.made, at.place, { path: at.stamp, text: "new" }, rename),
    done: () => rmSync(home, { recursive: true, force: true }),
  };
}

test("a new build and its stamp replace the staged ones together, and again on a second run", () => {
  for (const staged of [true, false]) {
    const f = fixture({ staged });
    try {
      f.put();
      assert.deepEqual(f.now(), ["new", "new"]);
      f.build(f.made, "newer");
      f.put();
      assert.deepEqual(f.now(), ["newer", "new"]);
      assert.deepEqual(readdirSync(f.home).sort(), ["BUILD.json", "next"]);
    } finally { f.done(); }
  }
});

test("a step that fails leaves the staged build and its name as they were", () => {
  for (const failing of [1, 2, 3]) {
    const f = fixture();
    let step = 0;
    try {
      assert.throws(() => f.put((from, to) => {
        step += 1;
        if (step === failing) throw new Error("the folder is in use");
        renameSync(from, to);
      }), /in use/);
      assert.deepEqual(f.now(), ["old", "old"], `step ${failing}`);
      f.put();
      assert.deepEqual(f.now(), ["new", "new"], "the next run finishes");
    } finally { f.done(); }
  }
});

test("a run that is killed never leaves one build under another's name", () => {
  for (const after of [0, 1, 2]) {
    const f = fixture();
    try {
      // A child that ends without a word after so many steps, as a power cut would.
      const code = `import { renameSync } from "node:fs"; import { putInPlace } from ${JSON.stringify(new URL("../scripts/put-in-place.mjs", import.meta.url).href)};
        let step = 0;
        putInPlace(${JSON.stringify(f.made)}, ${JSON.stringify(f.place)}, { path: ${JSON.stringify(f.stamp)}, text: "new" }, (from, to) => { if (step++ === ${after}) process.exit(9); renameSync(from, to); });`;
      assert.equal(spawnSync(process.execPath, ["--input-type=module", "-e", code]).status, 9);
      const [build, stamp] = f.now();
      assert.ok(build === null || build === stamp, `${after} steps: ${build} named ${stamp}`);
      f.put();
      assert.deepEqual(f.now(), ["new", "new"]);
      assert.deepEqual(readdirSync(f.home).sort(), ["BUILD.json", "next"]);
    } finally { f.done(); }
  }
});

test("both staging scripts put builds in place this way", () => {
  assert.match(read("scripts/stage-ui.mjs"), /putInPlace\(tmp, join\(UI, "staged"\)\)/);
  assert.doesNotMatch(read("scripts/stage-ui.mjs"), /rmSync\(join\(UI, "staged"\)/);
  assert.doesNotMatch(read("scripts/stage-update.mjs"), /rmSync\((STAMP|join\(UPDATE, "next"\))/);
});

// The real script with a stand-in for the build. Windows starts npx another way.
test("a failed build keeps the staged update and its identity; a good one replaces both", { skip: process.platform !== "linux" && "uses a stand-in for npx" }, () => {
  const home = mkdtempSync(join(tmpdir(), "consilium-stage-run-"));
  try {
    const bin = join(home, ".local", "node", "bin");
    const data = join(home, "data");
    const update = join(data, "update");
    const release = join(home, "target", "release");
    mkdirSync(bin, { recursive: true });
    mkdirSync(join(update, "next"), { recursive: true });
    mkdirSync(release, { recursive: true });
    writeFileSync(join(update, "next", "VERSION"), "0.0.1\n");
    writeFileSync(join(update, "BUILD.json"), '{"version":"0.0.1","number":1,"commit":"abc"}\n');
    // A checkout of its own, so the test never writes into this one.
    const checkout = join(home, "checkout");
    mkdirSync(checkout);
    cpSync(join(root, "scripts"), join(checkout, "scripts"), { recursive: true });
    cpSync(join(root, "package.json"), join(checkout, "package.json"));
    const run = (npx) => {
      writeFileSync(join(bin, "npx"), `#!/bin/sh\n${npx}\n`, { mode: 0o755 });
      return spawnSync(process.execPath, [join(checkout, "scripts", "stage-update.mjs")], {
        env: { ...process.env, HOME: home, CONSILIUM_DATA: data, CARGO_TARGET_DIR: join(home, "target"), CONSILIUM_BUILD_NUMBER: "7", CONSILIUM_COMMIT: "def" }, encoding: "utf8",
      });
    };
    assert.equal(run("exit 1").status, 1);
    assert.equal(JSON.parse(readFileSync(join(update, "BUILD.json"), "utf8")).commit, "abc");
    assert.equal(readFileSync(join(update, "next", "VERSION"), "utf8"), "0.0.1\n");

    const good = run(`echo program > '${join(release, "consilium")}'`);
    assert.equal(good.status, 0, good.stderr);
    assert.deepEqual(JSON.parse(readFileSync(join(update, "BUILD.json"), "utf8")), { version: JSON.parse(read("package.json")).version, number: 7, commit: "def" });
    assert.equal(readFileSync(join(update, "next", "consilium"), "utf8"), "program\n");
    assert.deepEqual(readdirSync(update).sort(), ["BUILD.json", "next"]);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("the offline update can start npm on this system, and on Windows goes through the shell", () => {
  const [program, args, options] = npmCall(["--version"]);
  assert.match(execFileSync(program, args, { ...options, encoding: "utf8" }), /^\d+\.\d+/);
  assert.deepEqual(npmCall(["run", "check:secrets"], "win32"), ["npm run check:secrets", [], { shell: true }]);
  assert.doesNotMatch(read("scripts/offline-update.mjs"), /check\("[^"]+", "npm"/);
});

test("a published release's tag is made from the commit its installers were built from", () => {
  const publish = read(".github/workflows/release.yml").split("\n  publish:\n")[1];
  assert.match(publish, /SHA: \$\{\{ needs\.prepare\.outputs\.sha \}\}/);
  assert.match(publish, /gh release edit "\$TAG" .*--target "\$SHA" --draft=false/);
});
