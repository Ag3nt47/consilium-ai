import assert from "node:assert/strict";
import test from "node:test";
import { commandDisclosure } from "../src/command-disclosure.mjs";

test("completed command prompts collapse for every native shell", () => {
  for (const shell of ["Terminal", "zsh", "PowerShell", "Command Prompt"]) {
    assert.deepEqual(commandDisclosure({
      promptShell: shell,
      promptOutcome: "success",
    }), {
      label: `${shell} command`,
      outcome: "success",
    });
  }
});

test("Terminal command output collapses only after the next message", () => {
  const receipt = {
    outputShell: "Terminal",
    outputOutcome: "failed",
  };
  assert.equal(commandDisclosure(receipt), null);
  assert.deepEqual(commandDisclosure({ ...receipt, collapseOutput: true }), {
    label: "Terminal output",
    outcome: "failed",
  });
});

test("running and unfinished command prompts remain open", () => {
  assert.equal(commandDisclosure({
    promptShell: "Terminal",
    promptOutcome: "success",
    running: true,
  }), null);
  assert.equal(commandDisclosure({ promptShell: "Terminal" }), null);
  assert.equal(commandDisclosure({ promptOutcome: "success" }), null);
});
