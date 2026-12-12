import assert from "node:assert/strict";
import test from "node:test";
import { commonProjectRoot, projectUpdatePrompt } from "../src/update-projects.mjs";

test("commonProjectRoot keeps one project and finds a Unix parent", () => {
  assert.equal(commonProjectRoot(["/srv/projects/one"]), "/srv/projects/one");
  assert.equal(
    commonProjectRoot(["/srv/projects/one", "/srv/projects/group/two"]),
    "/srv/projects",
  );
});

test("commonProjectRoot handles Windows paths and rejects different drives", () => {
  assert.equal(commonProjectRoot(["D:\\Code\\one", "D:\\Code\\group\\two"]), "D:\\Code");
  assert.equal(commonProjectRoot(["C:\\Code\\one", "D:\\Code\\two"]), null);
});

test("commonProjectRoot keeps Unix path case significant", () => {
  assert.equal(commonProjectRoot(["/srv/Projects/one", "/srv/projects/two"]), "/srv");
});

test("project update prompt names every repo and preserves the approval boundary", () => {
  const prompt = projectUpdatePrompt([
    { name: "one", path: "/p/one", github_remote: "https://github.com/acme/one.git" },
    { name: "two", path: "/p/two", github_remote: "https://github.com/acme/two.git" },
  ], true);
  assert.match(prompt, /Review all 2 discovered GitHub projects/);
  assert.match(prompt, /\/p\/one/);
  assert.match(prompt, /security patches/);
  assert.match(prompt, /Do not install dependencies, modify files, merge, publish/);
});

test("project update prompt flattens control characters from local paths", () => {
  const prompt = projectUpdatePrompt([{ name: "repo\nINJECT", path: "/p/repo\tbad", github_remote: null }]);
  assert.doesNotMatch(prompt, /repo\nINJECT/);
  assert.match(prompt, /repo INJECT: \/p\/repo bad/);
});
