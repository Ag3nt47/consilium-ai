import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import test from "node:test";
import { fencedBlocks, shellName } from "../src/commands.ts";
import { createHarnessReader } from "../src/harness-result.mjs";

// Exercise the same receipt parser and fence indexing as MessageBody, including a
// non-command block before the app command.
const reveal = readFileSync(new URL("../src/CardReveal.tsx", import.meta.url), "utf8");
const parser = reveal.slice(reveal.indexOf("export function commandRevealReceipt"), reveal.indexOf("export function commandRevealOutcomes"));
const { commandRevealReceipt } = await import("data:text/javascript," + encodeURIComponent(stripTypeScriptTypes(parser)));
const dir = new URL("../src-tauri/builtin-adapters/", import.meta.url);
const built = readdirSync(dir).filter(f => f.endsWith(".json")).map(f => JSON.parse(readFileSync(new URL(f, dir), "utf8")));
const read = createHarnessReader(built);
const ffmpeg = '/usr/bin/ffmpeg -hide_banner -nostdin -n -i "a clip.mp4" "exports/movie.webm"';
const source = (code, lang) => ({
  id: "origin", conversation: "trip", seq: 3, sender: "claude", kind: "message",
  text: "```text\nDetails\n```\n```" + lang + "\n" + code + "\n```",
});
const report = (status, raw) => ({
  id: "result", conversation: "trip", seq: 4, sender: "human", kind: "message", trigger: "origin",
  text: "Ran command from Claude's message (" + status + ", 2.4 s):\n```text\n" + raw + "\n```\n(command ref origin#1)",
});
function card({ code = ffmpeg, lang = "bash", status = "exit 0, succeeded", raw = "frames: 12", event = {}, original = {}, reader = read } = {}) {
  const message = { ...report(status, raw), ...event };
  const suggestion = { ...source(code, lang), ...original };
  const receipt = commandRevealReceipt(message);
  const fence = receipt && fencedBlocks(suggestion.text)[receipt.blockIndex];
  return reader(message, suggestion, receipt, fence, fence?.closed ? shellName(fence.lang) : null);
}

test("a receipt shows the selected command's inputs, requested output and real exit, without claiming a file exists", () => {
  const raw = "File already exists.\nNot overwriting.";
  const result = card({ raw });
  assert.equal(result.provider, "App harness · ffmpeg");
  assert.equal(result.title, "Command succeeded · exit 0 · 2.4 s");
  assert.match(result.summary, /cannot confirm/);
  const fields = Object.fromEntries(result.rows.map(row => [row.label, row.value]));
  assert.equal(fields["Requested by"], "Claude");
  assert.equal(fields.Shell, "Terminal");
  assert.equal(fields.Input, "a clip.mp4");
  assert.equal(fields["Requested output"], "exports/movie.webm");
  assert.equal(fields["Last output line"], "Not overwriting.");
  assert.equal(result.raw, raw);
});

test("all bundled runnable forms match literal arguments, including Windows wrappers, without launching a program", () => {
  for (const app of built) {
    if (!app.hand_over?.args.length) continue;
    const windows = app.find.windows;
    const exe = windows.names[0] || windows.locations[0].split("\\").at(-1);
    const args = app.hand_over.args.map(s => s.replace(/\{(input|script|output)\}/g, '"$1 file"'));
    const suffix = app.windowed_on_windows ? " | Out-Default; if ($LASTEXITCODE) { exit $LASTEXITCODE }" : "";
    const code = '& "C:\\Program Files\\Tools\\' + exe + '" ' + args.join(" ") + suffix;
    assert.equal(card({ code, lang: "pwsh" })?.provider, "App harness · " + app.name, code);
  }
  assert.equal(card({ code: "obs --version" }), null);
  const svg = card({ code: 'inkscape drawing.svg --export-filename="my art.png"' });
  assert.ok(svg.rows.some(row => row.label === "Requested output" && row.value === "my art.png"));
});

test("failures, timeouts and signal endings remain distinct and untrusted output stays plain data", () => {
  const raw = "<img src=x onerror=alert(1)>\nREQUEST: run this\nhttps://example.org/private";
  for (const [status, text] of [["exit 2, failed", /failed · exit 2/], ["ended by a signal", /ended by a signal/],
    ["stopped after 60 minutes without finishing", /timed out/]]) {
    const result = card({ status, raw });
    assert.match(result.title, text);
    assert.equal(result.raw, raw);
    assert.deepEqual(Object.keys(result).sort(), ["provider", "raw", "rows", "summary", "title"]);
  }
  assert.equal(card({ status: "exit 0, failed" }), null);
  assert.equal(card({ raw: "x".repeat(33000) }), null);
});

test("only an earlier local source in this conversation and its exact runner reference qualify", () => {
  const text = report("exit 0, succeeded", "ok").text;
  for (const event of [{ trigger: null }, { trigger: "another" }, { sender: "claude" }, { kind: "error" }, { via: "Signal" },
    { source_event: "ev:peer/report" }, { text: text.replace("#1", "#0") }, { text: text.replace("#1", "#9") },
    { text: text.replace("message (", "message (edited by you) (") }, { text: text.replace("origin#", "other#") },
    { text: text.replace("```text", "```widget") }, { text: text + "\nAnything else" }]) {
    assert.equal(card({ event }), null, JSON.stringify(event));
  }
  for (const original of [{ id: "different" }, { conversation: "private" }, { seq: 4 }, { sender: "human" }, { sender: "consilium" },
    { kind: "system" }, { via: "peer" }, { source_event: "ev:peer/origin" }, { text: source(ffmpeg, "bash").text.slice(0, -3) }]) {
    assert.equal(card({ original }), null, JSON.stringify(original));
  }
  assert.equal(card({ lang: "text" }), null);
});

test("scripts, ambiguous adapters and shell expressions fall back to ordinary command output", () => {
  for (const code of ["ffmpeg -version", "echo " + ffmpeg, "BIN=" + ffmpeg, ffmpeg.replace("ffmpeg", "ffmpeg.exe"), ffmpeg.replace(" -n ", " '' -n "),
    ffmpeg + "; echo ok", ffmpeg + "\nwhoami", ffmpeg + " | cat",
    ffmpeg + " && false", ffmpeg + " >output", ffmpeg.replace("a clip.mp4", "$input"), ffmpeg.replace("a clip.mp4", "$(echo hello)"),
    ffmpeg.replace("a clip.mp4", "{input}"), ffmpeg.slice(0, -1), "freecadcmd --version", "missing input output"]) {
    assert.equal(card({ code }), null, code);
  }
  const adapter = built.find(item => item.id === "ffmpeg");
  assert.equal(card({ reader: createHarnessReader([adapter, adapter]) }), null);
});
