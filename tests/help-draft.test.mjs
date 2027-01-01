import test from "node:test";
import assert from "node:assert/strict";
import { draftChoices, draftFromHelp, MAX_HELP } from "../src/features/tool-wrappers/help-draft.mjs";

const help = `Usage: scout [OPTIONS] COMMAND
Commands:
  status  Show the current state
  publish  Upload the report
  list  Inspect the list
Options:
  -h, --help  Show help
  --version  Show the version
  --output FILE  Output path
  --force  Overwrite
Examples:
  scout status --force
  --short  Not an option row`;
const opt = (...names) => ({ names, value: "", does: "original inspection" });
const tool = {
  name: "scout", before: [], read_from: "its --help", allowed: [],
  described: {
    commands: [opt("status"), opt("publish")],
    options: [opt("-h", "--help"), opt("--force"), { ...opt("--version"), value: "FILE" }],
  },
};

test("a pasted table yields only familiar names, never descriptions, positional values or examples", () => {
  const draft = draftFromHelp(help.replaceAll("\n", "\r\n"));
  assert.deepEqual(draft, { name: "scout", entries: ["status", "list", "-h, --help", "--version"] });
  assert.deepEqual(draftFromHelp(help), draft);
  const original = structuredClone(tool);
  assert.deepEqual(draftChoices(tool, draft), ["status", "-h"]);
  assert.deepEqual(tool, original);
});

test("a draft cannot widen an alias, pick a different program or change saved grants", () => {
  const draft = draftFromHelp("Usage: scout\nFlags:\n  --help  A shorter alias list");
  assert.deepEqual(draftChoices(tool, draft), []);
  for (const changed of [{ name: "Scout" }, { before: ["till.js"] }, { read_from: "bin/till" }, { allowed: ["publish"] }]) {
    assert.deepEqual(draftChoices({ ...tool, ...changed }, draftFromHelp(help)), []);
  }
  assert.deepEqual(draftChoices(tool, { name: "scout", entries: ["--force", "publish"] }), []);
  assert.deepEqual(draftChoices(tool, null), []);
});

test("control characters, conflicting programs, incomplete tables and oversized inputs fail closed", () => {
  for (const input of [
    "", "Options:\n  --version", "Usage: ../scout\nCommands:\n  status  Show", help + "\nUsage: other",
    "Usage: scout\nCommands:\n  status;execute  Show", "Usage: scout\nFlags:\n  --help=FILE  Write",
    "Usage: scout\nOptions:\n  --help, --force  Extra alias", help + "\u202e", help + "\x1b[0m",
    help + "\n" + "a".repeat(1025), help + "\n".repeat(1501), "a".repeat(MAX_HELP + 1),
  ]) assert.throws(() => draftFromHelp(input));
});
