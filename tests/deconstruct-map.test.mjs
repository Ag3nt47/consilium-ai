import test from "node:test";
import assert from "node:assert/strict";
import { effectTone, graphOf, leftOut, needs, usedPackages } from "../src/features/deconstruct/map.mjs";

const part = (id, role, more = {}) => ({ id, role, language: "TypeScript", files: [`${id}/a.ts`], lines: 10, entries: [], packages: [], level: 0, ...more });
const map = {
  parts: [part("src/lib", "code"), part("src/app/deep/view", "interface", { entries: ["x"], packages: ["react"] }), part("tests", "tests")],
  links: [{ from: "src/app/deep/view", to: "src/lib", count: 2, examples: ["a uses b"] }, { from: "tests", to: "src/lib", count: 1, examples: ["t uses b"] }],
  circles: [], files: [{ path: "a", missing: ["gone.ts"] }], not_followed: ["Zig"],
  packages: [{ name: "react", version: "1", kind: "npm", dev: false, manifest: "package.json" }, { name: "react", version: "2", kind: "npm", dev: false, manifest: "b/package.json" }, { name: "idle", version: "1", kind: "npm", dev: false, manifest: "package.json" }],
  skipped: { secret: 1, too_big: 2, not_text: 0, links: 0, stopped: null },
};

test("the picture holds only the asked roles and no arrow without both its ends", () => {
  const some = graphOf(map, new Set(["code", "interface"]));
  assert.deepEqual(some.nodes.map((node) => node.id), ["src/lib", "src/app/deep/view"]);
  assert.deepEqual(some.edges.map((edge) => `${edge.from}>${edge.to}`), ["src/app/deep/view>src/lib"]);
  assert.equal(graphOf(map).nodes.length, 3);
  assert.equal(graphOf({ ...map, circles: [["src/lib", "tests"]] }).nodes[0].tone, "warn");
});

test("what a part uses and what uses it are kept apart", () => {
  assert.deepEqual([needs(map, "src/lib").uses.length, needs(map, "src/lib").usedBy.length], [0, 2]);
});

test("what the map leaves out is said", () => {
  const said = leftOut(map).join(" ");
  for (const words of ["1 file holds a secret", "2 files are too large", "Zig", "1 name leads"]) assert.ok(said.includes(words), words);
  const more = leftOut({ ...map, skipped: { ...map.skipped, not_text: 3, folders: ["build"] } }).join(" ");
  assert.ok(more.includes("3 files are not text") && more.includes("A copy leaves them out") && more.includes("build"));
  assert.ok(leftOut({ ...map, skipped: { ...map.skipped, stopped: "4000 files" } })[0].includes("not complete"));
});

test("a package stands once, with the parts that name it", () => {
  assert.deepEqual(usedPackages(map).map((item) => [item.name, item.parts.length]), [["react", 1], ["idle", 0]]);
});

test("an effect that is not known is never shown as harmless", () => {
  assert.equal(effectTone("deletes"), "bad");
  assert.notEqual(effectTone("something-new"), "good");
});
