import assert from "node:assert/strict";
import test from "node:test";
import { folderContains, focusPrompt, focusScope, updateAllPrompt } from "../src/update-menu-prompts.mjs";

test("folderContains accepts the folder and its descendants only", () => {
  assert.equal(folderContains("/u/Projects", "/u/Projects"), true);
  assert.equal(folderContains("/u/Projects/", "/u/Projects/app"), true);
  assert.equal(folderContains("/u/Projects", "/u/Projects-old/app"), false);
  assert.equal(folderContains("C:\\Work", "C:/Work/app"), true);
  assert.equal(folderContains("C:\\Work", "\\\\?\\C:\\work\\app"), true);
  assert.equal(folderContains("\\\\server\\share", "\\\\?\\UNC\\server\\share\\app"), true);
  assert.equal(folderContains(null, "/u"), false);
});

test("focus prompt names every chosen project", () => {
  assert.match(focusPrompt([{ path: "/p/a", label: "o/a" }]), /work only on o\/a \(\/p\/a\)/);
  const many = focusPrompt([{ path: "/p/a", label: "o/a" }, { path: "/p/b", label: "o/b" }]);
  assert.match(many, /these 2 projects/);
  assert.match(many, /o\/b \(\/p\/b\)/);
});

test("update-all prompt lists the concrete inventory", () => {
  const text = updateAllPrompt("/p", [{ path: "/p/a", github: "o/a" }, { path: null, github: "o/b" }]);
  assert.match(text, /each of these 2 GitHub projects from my account/);
  assert.match(text, /^- o\/a \(\/p\/a\)$/m);
  assert.match(text, /^- o\/b \(https:\/\/github\.com\/o\/b\)$/m);
  assert.match(text, /claimed with TASK: lines/);
  assert.match(text, /work in worktrees, open one PR per project/);
  assert.match(focusPrompt([{ path: null, label: "o/b" }]), /o\/b \(https:\/\/github\.com\/o\/b\)/);
});

test("focus scope is the project, the shared parent, or the root", () => {
  const root = "/Users/me/Projects";
  assert.equal(focusScope([{ path: "/Users/me/Projects/app", label: "app" }], root), "/Users/me/Projects/app");
  assert.equal(
    focusScope([{ path: "/Users/me/Projects/web/a", label: "a" }, { path: "/Users/me/Projects/web/b", label: "b" }], root),
    "/Users/me/Projects/web",
  );
  assert.equal(focusScope([{ path: "/Users/me/Projects/a", label: "a" }, { path: "/Users/me/Projects/b", label: "b" }], root), root);
  assert.equal(focusScope([{ path: "/a/x", label: "x" }, { path: "/b/y", label: "y" }], root), root);
});
