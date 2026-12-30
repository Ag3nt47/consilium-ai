import assert from "node:assert/strict";
import test from "node:test";
import { MOST, layoutCode, layoutDebate, layoutHistory, neighbours, partOf } from "../src/features/space/layout.mjs";

const apart = (a, b) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);

test("files that use each other stand closer than files that do not, and always in the same place", () => {
  const files = Array.from({ length: 40 }, (_, at) => ({ path: `src/${at < 20 ? "a" : "b"}/f${at}.ts`, lines: 50 }));
  const code = { files, uses: Array.from({ length: 19 }, (_, at) => [0, at + 1]) };
  const graph = layoutCode(code);
  assert.deepEqual(graph, layoutCode(code));
  assert.deepEqual(graph.groups, [{ name: "src/a", count: 20 }, { name: "src/b", count: 20 }]);
  const mean = (list) => list.reduce((sum, one) => sum + apart(graph.nodes[0], one), 0) / list.length;
  assert.ok(mean(graph.nodes.slice(1, 20)) < mean(graph.nodes.slice(20)) / 1.5);
  for (const [at, one] of graph.nodes.entries()) for (const other of graph.nodes.slice(at + 1)) assert.ok(apart(one, other) > 0.3, `${one.id} stands on ${other.id}`);
  assert.equal(partOf("index.ts"), "top of the project");
});

test("a large project keeps its best connected files and says how many are left out", () => {
  const files = Array.from({ length: MOST + 50 }, (_, at) => ({ path: `f${at}.ts`, lines: 1 }));
  const graph = layoutCode({ files, uses: [[MOST + 49, MOST + 48]] });
  assert.equal(graph.nodes.length, MOST);
  assert.equal(graph.hidden, 50);
  assert.deepEqual(graph.edges.map(([a, b]) => [graph.nodes[a].id, graph.nodes[b].id]), [[`f${MOST + 49}.ts`, `f${MOST + 48}.ts`]]);
});

test("the history has a trunk, a branch beside it, and a join", () => {
  const commit = (id, parents, refs = []) => ({ id, parents, refs, ts: 0, by: "Ada", subject: id });
  const { nodes, edges } = layoutHistory({ commits: [commit("join", ["two", "side"], ["main"]), commit("side", ["one"], ["work"]), commit("two", ["one"]), commit("one", []), commit("old", ["gone"])] });
  const at = Object.fromEntries(nodes.map((node) => [node.id, node]));
  for (const id of ["join", "two", "one"]) assert.equal(Math.hypot(at[id].x, at[id].z), 0, `${id} is on the trunk`);
  assert.ok(Math.hypot(at.side.x, at.side.z) > 1);
  assert.ok(at.join.y > at.side.y && at.two.y > at.one.y, "newest on top");
  assert.deepEqual(edges.map(([a, b]) => `${nodes[a].id} ${nodes[b].id}`), ["join two", "join side", "side one", "two one"], "a parent that is not there gets no line");
});

test("a message answers whom it names, or else whoever asked last", () => {
  const said = (id, sender, text, kind = "message") => ({ id, sender, text, kind });
  const { nodes, edges, groups } = layoutDebate([said("q", "human", "Which one? @claude"), said("a", "claude", "This."), said("n", "consilium", "A note"), said("s", "claude", "x", "seen"), said("b", "gpt", "I disagree with @Claude."), said("c", "gemini", "Both.")], (id) => (id === "claude" ? "Claude" : id));
  assert.deepEqual(nodes.map((node) => node.id), ["q", "a", "b", "c"]);
  assert.deepEqual(edges.map(([a, b]) => `${nodes[a].id} ${nodes[b].id}`), ["a q", "b a", "c q"]);
  assert.equal(groups.length, 4);
  assert.deepEqual(neighbours(edges, 0), { to: [], from: [1, 3] });
  assert.deepEqual(layoutDebate([], String).nodes, []);
});
