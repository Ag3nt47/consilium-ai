// The code that is generated from an API description, run against a service on this computer.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { pathToFileURL } from "node:url";
import { LANGUAGES, MARK, python, typescript } from "../src/features/api-clients/generate.mjs";
import { asJson, readYaml } from "../src/features/api-clients/yaml.mjs";

const fixture = (name) => readFile(new URL(`./fixtures/${name}`, import.meta.url), "utf8");
const KEY = "pet-key-for-tests";

async function service(run) {
  const seen = [];
  const server = createServer((request, response) => {
    let body = "";
    request.on("data", (part) => { body += part; });
    request.on("end", () => {
      seen.push({ method: request.method, url: request.url, key: request.headers["x-api-key"], trace: request.headers["x-trace"], body: body && JSON.parse(body) });
      const say = (status, value, headers = {}) => { response.writeHead(status, { "content-type": "application/json", ...headers }); response.end(value === undefined ? "" : JSON.stringify(value)); };
      if (request.url === "/v1/pets/none") say(404, { why: "no such pet" });
      else if (request.url === "/v1/pets/away") say(302, undefined, { location: "/v1/pets" });
      else if (request.method === "DELETE") say(204);
      else say(200, { id: "7", name: "Bo", kind: "cat" });
    });
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  try { return await run(`http://127.0.0.1:${server.address().port}/v1`, seen); } finally { server.closeAllConnections(); await new Promise((done) => server.close(done)); }
}

async function folder(run) {
  const dir = await mkdtemp(join(tmpdir(), "consilium-api-"));
  try { return await run(dir); } finally { await rm(dir, { recursive: true, force: true }); }
}

/** What both clients have to have sent, whatever the language. */
const SENT = [
  { method: "GET", url: "/v1/pets?limit=2&tag=a+b&tag=c%26d", key: KEY, trace: "t1", body: "" },
  { method: "POST", url: "/v1/pets", key: KEY, trace: undefined, body: { name: "Bo", kind: "cat" } },
  { method: "GET", url: "/v1/pets/a%2F..%3Fb", key: KEY, trace: undefined, body: "" },
  { method: "DELETE", url: "/v1/pets/7", key: KEY, trace: undefined, body: "" },
  { method: "GET", url: "/v1/pets/none", key: KEY, trace: undefined, body: "" },
  { method: "GET", url: "/v1/pets/away", key: KEY, trace: undefined, body: "" },
];

test("the generated TypeScript client calls what the description says", async () => {
  const api = JSON.parse(await fixture("pet-api.model.json"));
  await service((base, seen) => folder(async (dir) => {
    const file = join(dir, "client.ts");
    await writeFile(file, typescript(api, base));
    // Node leaves the types out and runs the rest as it stands.
    const { Client, ApiError } = await import(pathToFileURL(file).href);
    const client = new Client({ key: KEY });
    assert.deepEqual(await client.listPets({ xTrace: "t1", limit: 2, tag: ["a b", "c&d"] }), { id: "7", name: "Bo", kind: "cat" });
    await client.listPets2({ body: { name: "Bo", kind: "cat" } });
    await client.getPetsPetId({ petId: "a/..?b" });
    assert.equal(await client.class_({ petId: "7" }), undefined);
    await assert.rejects(client.getPetsPetId({ petId: "none" }), (error) => error instanceof ApiError && error.status === 404 && error.body.why === "no such pet");
    await assert.rejects(client.getPetsPetId({ petId: "away" }), "a redirect would take the key along");
    await assert.rejects(client.getPetsPetId({ petId: ".." }), /only dots/);
    assert.deepEqual(seen, SENT);
  }));
});

test("the generated Python client calls the same", async (t) => {
  const api = JSON.parse(await fixture("pet-api.model.json"));
  const run = (program, args, options) => new Promise((done) => {
    const child = spawn(program, args, options);
    let out = "";
    child.stdout?.on("data", (part) => { out += part; }); child.stderr?.on("data", (part) => { out += part; });
    child.on("error", () => done({ code: null, out })); child.on("close", (code) => done({ code, out }));
  });
  let program = "";
  for (const name of ["python3", "python"]) if ((await run(name, ["-c", "import sys; sys.exit(sys.version_info < (3, 8))"], {})).code === 0) { program = name; break; }
  if (!program) return t.skip("there is no Python on this computer");
  await service((base, seen) => folder(async (dir) => {
    await writeFile(join(dir, "client.py"), python(api, base));
    await writeFile(join(dir, "use.py"), `
import typing, client
c = client.Client(key=${JSON.stringify(KEY)})
typing.get_type_hints(c.list_pets_2)
assert c.list_pets(x_trace="t1", limit=2, tag=["a b", "c&d"]) == {"id": "7", "name": "Bo", "kind": "cat"}
c.list_pets_2(body={"name": "Bo", "kind": "cat"})
c.get_pets_pet_id(pet_id="a/..?b")
assert c.class_(pet_id="7") is None
for pet, status in (("none", 404), ("away", 302)):
    try:
        c.get_pets_pet_id(pet_id=pet)
        raise SystemExit("no error for " + pet)
    except client.ApiError as error:
        assert error.status == status, error.status
try:
    c.get_pets_pet_id(pet_id="..")
    raise SystemExit("dots were sent")
except ValueError:
    pass
`);
    const done = await run(program, ["use.py"], { cwd: dir, env: { ...process.env, NO_PROXY: "127.0.0.1", no_proxy: "127.0.0.1", PYTHONDONTWRITEBYTECODE: "1" } });
    assert.equal(done.code, 0, done.out);
    assert.deepEqual(seen, SENT);
  }));
});

test("words from a description never become code", async () => {
  const api = JSON.parse(await fixture("pet-api.model.json"));
  const bad = "x */ stop() /*\nimport os\u2028\"\"\" ${stop()} `";
  api.title = bad;
  api.operations = [{ id: "constructor", method: "GET", path: `/a"b\${x}`, about: bad, params: [{ name: "class", place: "query", required: false, about: bad, kind: { is: "text" } }, { name: "a\"];stop()", place: "query", required: true, about: "", kind: { is: "choice", of: [bad] } }], body: null, answer: null }];
  api.types = { "a b; stop()": { is: "object", more: null, fields: [{ name: "x\"; stop()", required: true, about: bad, kind: { is: "null" } }] }, "A B stop": { is: "text" }, Exception: { is: "text" }, ValueError: { is: "text" } };
  await folder(async (dir) => {
    const file = join(dir, "client.ts");
    await writeFile(file, typescript(api, "https://example.org/\"+stop()+\""));
    globalThis.stop = () => { throw new Error("it ran"); };
    try {
      const { Client } = await import(pathToFileURL(file).href);
      let asked = "";
      const client = new Client({ fetch: async (url) => { asked = url; return new Response("{}"); } });
      await client.constructor_({ class_: "1", aStop: bad });
      assert.ok(asked.startsWith("https://example.org/\"+stop()+\"/a\"b${x}?class=1&a%22%5D%3Bstop%28%29="), asked);
    } finally { delete globalThis.stop; }
  });
  assert.match(python(api, "https://example.org"), /^Exception_ = str\nValueError_ = str$/m, "a type does not take the name of what the client itself needs");
  for (const line of python(api, "https://example.org").split("\n")) assert.ok(!line.trim().startsWith("import os"), line);
  for (const { make } of LANGUAGES) assert.ok(make(api, "https://example.org").split("\n")[0].includes(MARK), "the engine writes only over files with this line");
});

test("YAML is read as JSON would say it, and refused where it could be misread", async () => {
  assert.deepEqual(JSON.parse(asJson(await fixture("pet-api.yaml"))), JSON.parse(await fixture("pet-api.json")));
  assert.equal(asJson('{"a": 1}'), '{"a": 1}');
  assert.deepEqual(readYaml([
    "a: |", "  one", "    two # kept", "", "  three", "", "b: >-", "  folded", "  text", "", "  next", "c: plain", "  goes on # gone", "d:", "- 1", "- x: 1", "  y: [a, 'b, c', {d: 0x}]",
    "-", "  - no", "  - 1e3", "e: 'it''s'", "f: \"tab\\tand \\u00e9\"", "\"200\": {}", "g: http://x.example/a#b", "h: ~", "i: [a,", "  b]", "j: 1.10.0", "k: 007",
  ].join("\r\n")), {
    a: "one\n  two # kept\n\nthree\n", b: "folded text\nnext", c: "plain goes on", d: [1, { x: 1, y: ["a", "b, c", { d: "0x" }] }, ["no", 1000]], e: "it's", f: "tab\tand é", 200: {}, g: "http://x.example/a#b", h: null, i: ["a", "b"], j: "1.10.0", k: "007",
  });
  assert.deepEqual(readYaml("a: 'one\n\n  two\n  three'\nb: \"four\\\n  \\ five\\n\n\n  six\"\nc: >-\n  x\n\n    y\n\n  z"), { a: "one\ntwo three", b: "four five\n\nsix", c: "x\n\n  y\n\nz" }, "line ends in a text");
  assert.equal(Object.getPrototypeOf(readYaml("__proto__: {x: 1}")), Object.prototype);
  for (const [text, why] of [["a: &x 1", /Line 1: .*anchor/], ["a: 1\nb: *x", /Line 2: .*alias/], ["a: 1\na: 2", /twice/], ["<<: {a: 1}", /merges/], ["a: !!str 1", /tag/], ["a: 1\n---\nb: 2", /more than one document/],
    ["a: \"open", /not closed/], ["a: [1, 2", /not closed/], ["a:\n\tb: 1", /tab/], ["a: b: c", /second key/], ["a: {? b : 1}", /question mark/], ["a: 1\n  b: 2", /./], ["a:\n    b: 1\n  c: 2", /fits nowhere/]]) assert.throws(() => readYaml(text), why, text);
});
