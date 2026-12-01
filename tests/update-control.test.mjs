import assert from "node:assert/strict";
import test from "node:test";
import { updateControl } from "../src/update-control.mjs";

const idle = { updating: false, staged: null, screenUpdate: false, phase: null, downloading: "", available: null };

test("with nothing known, the one button offers a GitHub check", () => {
  const control = updateControl(idle);
  assert.equal(control.label, "Check for update");
  assert.equal(control.action, "check");
  assert.equal(control.emblem, "still");
});

test("checking and downloading show their emblem and can't be clicked", () => {
  const checking = updateControl({ ...idle, phase: "checking" });
  assert.deepEqual([checking.label, checking.action, checking.emblem], ["Checking GitHub…", null, "checking"]);
  const downloading = updateControl({ ...idle, phase: "downloading", downloading: "v0.3.65", available: { version: "v0.3.65", unreleased: false } });
  assert.deepEqual([downloading.label, downloading.action, downloading.emblem], ["Downloading 0.3.65…", null, "downloading"]);
  assert.equal(updateControl({ ...idle, phase: "downloading" }).label, "Downloading update…");
});

test("a staged version wins over everything but an install in progress", () => {
  const busy = { ...idle, staged: "0.3.65", screenUpdate: true, phase: "downloading", downloading: "0.3.66", available: { version: "v0.3.66", unreleased: false } };
  const ready = updateControl(busy);
  assert.deepEqual([ready.label, ready.action, ready.tone], ["Update Now · 0.3.65", "install", "ready"]);
  const installing = updateControl({ ...busy, updating: true });
  assert.deepEqual([installing.label, installing.action], ["Updating…", null]);
});

test("a screen-only update is applied from the same button", () => {
  const control = updateControl({ ...idle, screenUpdate: true });
  assert.deepEqual([control.label, control.action], ["Apply screen update", "install"]);
});

test("a release that isn't downloaded yet can be retried, and one without an installer opens GitHub", () => {
  const released = updateControl({ ...idle, available: { version: "v0.3.65", unreleased: false } });
  assert.deepEqual([released.label, released.action], ["0.3.65 available", "check"]);
  const unreleased = updateControl({ ...idle, available: { version: "0.3.66", unreleased: true } });
  assert.deepEqual([unreleased.label, unreleased.action], ["0.3.66 on GitHub", "open"]);
});
