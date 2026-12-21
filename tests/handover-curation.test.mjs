import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { curate, holdsSecret, withoutPersonalDetails } from "../scripts/curate-handovers.mjs";
import { decide, MIN_ROWS, score, silencesACheck } from "../scripts/shadow-eval.mjs";

const REPLY = "The test only needed a fixture. I added tests/fixtures/pager.sql and the pager test passes now.";
const handover = (id, request, attempt, model = "qwen2.5-coder:7b") =>
  JSON.stringify({ kind: "handover", id, ts: 1, conversation: "c", agent: "Qwen", model, request, attempt, reason: "r", handed_to: "claude" });
const resolution = (id, reply = REPLY) => JSON.stringify({ kind: "resolution", handover: id, ts: 2, by: "claude", reply });
// Put together here, so no file in this repository holds anything shaped like a key or a home folder.
const KEY = "AKIA" + "Q7ZT2MXN4LPD9RWB";
const HOME = "/ho" + "me/alex/work/pager";

test("only resolved, clean, distinct hand-overs become training pairs", () => {
  const attempt = "```bash\ncargo test pager\n```\nBEYOND: the pager test needs the staging database";
  const loop = "```bash\nnpm test\n```\n```bash\nnpm test\n```\n```bash\nnpm test\n```\nBEYOND: it keeps failing";
  const lines = [
    handover("a", "Fix the off-by-one error in src/pager.rs", attempt),
    resolution("a"),
    resolution("a", "A second reply for the same hand-over is not a second answer to learn from, however long it is."),
    handover("b", "Fix the off-by-one error in src/reader.rs", attempt),
    handover("c", "Fix the off-by-one error in src/pager.rs", attempt),
    resolution("c"),
    handover("d", "Deploy the pager service to staging", `export AWS_ACCESS_KEY_ID=${KEY}\nBEYOND: needs the deploy key`),
    resolution("d"),
    handover("e", "Make the test suite pass again please", loop),
    resolution("e"),
    handover("f", "Short one", "BEYOND: no"),
    resolution("f", "No."),
    "not json at all",
    JSON.stringify({ kind: "something_else" }),
    "",
  ];
  const { sft, dpo, heldOut, report } = curate(lines);
  assert.equal(report.read, 14);
  assert.equal(report.malformed, 2);
  assert.equal(report.handovers, 6);
  assert.deepEqual(report.dropped, { unresolved: 1, duplicate: 1, secret: 1, noisy: 1, too_short: 1 });
  assert.equal(report.pairs + report.held_out, 1);
  const rows = [...dpo, ...heldOut];
  assert.equal(rows.length, 1);
  assert.equal(rows[0].prompt, "Fix the off-by-one error in src/pager.rs");
  if (dpo.length) {
    assert.deepEqual(dpo[0], { prompt: rows[0].prompt, chosen: REPLY, rejected: attempt });
    assert.deepEqual(sft[0].messages.map((message) => message.role), ["user", "assistant"]);
  }
  assert.deepEqual(report.models, { "qwen2.5-coder:7b": 1 });
  assert.ok(!JSON.stringify({ sft, dpo, heldOut }).includes(KEY));
});

test("a request is either trained on or held out, never both", () => {
  const lines = [];
  for (let i = 0; i < 200; i += 1) {
    lines.push(handover(`h${i}`, `Rename the helper function number ${i} in src/util.rs`, `\`\`\`bash\ngrep -n helper_${i} src/util.rs\n\`\`\`\nBEYOND: cannot find it`));
    lines.push(resolution(`h${i}`));
  }
  const { dpo, heldOut, report } = curate(lines);
  assert.equal(report.pairs + report.held_out, 200);
  assert.ok(report.held_out >= 5 && report.held_out <= 45, `${report.held_out} held out of 200`);
  const trained = new Set(dpo.map((row) => row.prompt));
  assert.ok(heldOut.every((row) => !trained.has(row.prompt)));
  // The same log gives the same split every time.
  assert.deepEqual(curate(lines).heldOut, heldOut);
});

test("what identifies a person is taken out, and what is secret is recognised", () => {
  const mail = ["alex", "example.org"].join("@");
  assert.equal(withoutPersonalDetails(`Ask ${mail} about ${HOME}/src and C:\\Users\\Alex\\repo\\x.rs`), "Ask <email> about ~/work/pager/src and ~\\repo\\x.rs");
  assert.ok(holdsSecret(`key ${KEY}`));
  assert.ok(holdsSecret("password = hunter2hunter2"));
  assert.ok(!holdsSecret("password = [REDACTED value]"));
  assert.ok(!holdsSecret("the token is read from $DEPLOY_TOKEN"));
  assert.ok(!holdsSecret("fix the task-list-item-with-a-very-long-class-name style"));
});

test("the script refuses to write training data into a Git project and can run dry", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "consilium-curate-"));
  const log = path.join(dir, "handovers.jsonl");
  fs.writeFileSync(log, [handover("a", "Fix the off-by-one error in src/pager.rs", "```bash\ncargo test pager\n```\nBEYOND: needs the database"), resolution("a")].join("\n"));
  const script = path.resolve("scripts/curate-handovers.mjs");
  const dry = execFileSync(process.execPath, [script, log, "--dry-run"], { encoding: "utf8" });
  assert.match(dry, /"handovers": 1/);
  assert.match(dry, /Dry run: nothing was written\./);
  // A scratch project, not the checkout: the pre-commit hook runs tests from a snapshot without .git.
  const project = path.join(dir, "project");
  fs.mkdirSync(path.join(project, ".git"), { recursive: true });
  const inside = spawnSync(process.execPath, [script, log, path.join(project, "training-out")], { encoding: "utf8" });
  assert.equal(inside.status, 2);
  assert.match(inside.stderr, /is inside a Git project/);
  assert.ok(!fs.existsSync(path.join(project, "training-out")));
  const out = path.join(dir, "out");
  execFileSync(process.execPath, [script, log, out], { encoding: "utf8" });
  assert.deepEqual(fs.readdirSync(out).sort(), ["dpo.jsonl", "eval.jsonl", "report.json", "sft.jsonl"]);
  assert.equal(JSON.parse(fs.readFileSync(path.join(out, "report.json"), "utf8")).handovers, 1);
  fs.rmSync(dir, { recursive: true, force: true });
});

test("a candidate model is promoted only when it is clearly better on enough held-out requests", () => {
  assert.equal(score(REPLY, REPLY), 1);
  assert.equal(score("", REPLY), 0);
  assert.equal(score("// @ts-ignore\n" + REPLY, REPLY), 0, "an answer that silences a check scores nothing");
  assert.ok(silencesACheck("test.skip('last', () => {})") && !silencesACheck("skip to the next page"));
  const partial = score("I added a fixture", REPLY);
  assert.ok(partial > 0 && partial < 1);

  const rows = (count, base, candidate) => Array.from({ length: count }, () => ({ base, candidate }));
  assert.equal(decide(rows(MIN_ROWS, 0.5, 0.6)).promote, true);
  const few = decide(rows(MIN_ROWS - 1, 0.5, 0.9));
  assert.equal(few.promote, false);
  assert.match(few.reasons.join(" "), /held-out rows/);
  assert.match(decide(rows(40, 0.5, 0.51)).reasons.join(" "), /not 0\.02 better/);
  // Better on average, but clearly worse on more than one request in ten.
  const mixed = [...rows(30, 0.4, 0.9), ...rows(6, 0.8, 0.1)];
  assert.match(decide(mixed).reasons.join(" "), /clearly worse/);
  const silenced = [...rows(30, 0.5, 0.9), ...rows(2, 0.5, 0)];
  assert.match(decide(silenced).reasons.join(" "), /empty or check-silencing answers/);
});

test("shadow-eval never takes the tag in use as the candidate, and its dry run asks no model", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "consilium-shadow-"));
  const held = path.join(dir, "eval.jsonl");
  fs.writeFileSync(held, JSON.stringify({ prompt: "Fix the pager", reference: REPLY }) + "\n");
  const script = path.resolve("scripts/shadow-eval.mjs");
  const same = spawnSync(process.execPath, [script, "--eval", held, "--base", "m:7b", "--candidate", "m:7b"], { encoding: "utf8" });
  assert.equal(same.status, 2);
  assert.match(same.stderr, /never the one in use/);
  // The address is one nothing listens on: a dry run that asked a model would fail.
  const dry = execFileSync(process.execPath, [script, "--eval", held, "--base", "m:7b", "--candidate", "m:7b-adapter-v1", "--url", "http://127.0.0.1:9", "--dry-run"], { encoding: "utf8" });
  assert.match(dry, /1 held-out row\(s\) would be asked of m:7b and m:7b-adapter-v1/);
  fs.rmSync(dir, { recursive: true, force: true });
});
