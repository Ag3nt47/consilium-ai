import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { askedWords, citation, comparison, comparisonCoverage, marked, method, quoted, searched } from "../src/features/library/library.mjs";

const source = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

test("the words of the question are marked and no letter of the passage is lost", () => {
  assert.deepEqual(askedWords("how does the Installer work tag:release path:docs"), ["installer", "work"]);
  const text = "Installers (a+b) sign the installer.";
  const parts = marked(text, "installers a+b tag:x");
  assert.equal(parts.map((part) => part.text).join(""), text);
  assert.deepEqual(parts.filter((part) => part.hit).map((part) => part.text), ["Installer", "installer"]);
  assert.deepEqual(marked("plain", "tag:only"), [{ text: "plain", hit: false }]);
});

test("a passage in the message box carries its source and cannot end its own block", () => {
  assert.equal(citation({ path: "a.md", start: 4, end: 4 }), "a.md:4");
  const text = "```js\nrun()\n```\n````";
  const quote = quoted({ path: "docs/a.md", start: 3, end: 6, text }, "my notes, Home");
  assert.equal(quote, `From docs/a.md:3-6 (my notes, Home):\n\`\`\`\`\`text\n${text}\n\`\`\`\`\`\n`);
});

test("what was not looked into, and how the results were found, is said", () => {
  assert.equal(searched({ files: 1, passages: 1_200, left_out: { large: 0, private: 1, beyond: 2 } }),
    "1,200 passages in 1 file. Not looked into: 1 file named like one that holds passwords or keys, 2 files beyond the most one folder may have.");
  const model = { model: "", kept: 0, bytes: 0, problem: "" };
  assert.match(method(model), /^Found by the words in them\. Choose a model/);
  assert.match(method({ ...model, model: "one", problem: "it did not answer" }), /could not be used: it did not answer/);
  assert.match(method({ ...model, model: "one" }), /still to read/);
  assert.match(method({ ...model, model: "one", kept: 2 }), /by meaning, with one on this computer\. It has read 2 passages/);
  const same = { same: 3, differ: 0, only_here: 0, only_there: 0 };
  assert.equal(comparison(same), "Indexed text matches after normalizing whitespace (3 files).");
  assert.equal(comparison({ ...same, same: 1, only_there: 2 }), "1 text match after normalizing whitespace, 2 are only there.");
});

test("a file's text leaves this computer only by the two ways the person switches on", () => {
  for (const file of ["library.rs", "library_files.rs", "meaning_files.rs"]) {
    const text = source(`src-tauri/src/${file}`);
    assert.doesNotMatch(text, /reqwest|link_handle|peer_sync/, `${file} reaches no other computer`);
  }
  const library = source("src-tauri/src/library.rs"), sections = source("src-tauri/src/prompt_sections.rs");
  assert.match(sections, /name: "library-project"[^\n]*switch: Some\("library_passages"\)/);
  assert.match(sections, /name: "library-vault"[^\n]*switch: Some\("library_passages"\)/);
  assert.match(library, /ask\.access != Access::Chat/, "an AI that may not read the project is given none of it");
  const peers = source("src-tauri/src/peer_library.rs");
  assert.match(peers.slice(peers.indexOf("async fn answer(")), /^[\s\S]{0,260}is_on\(data, SWITCH\)/, "a linked computer is answered only while the switch is on");
});

test("copy coverage counts indexed paths once and reports differences beyond the displayed list", () => {
  const empty = { same: 0, differ: 0, only_here: 0, only_there: 0, here: [], there: [], changed: [] };
  assert.equal(comparisonCoverage(empty), "");
  assert.equal(comparisonCoverage({ ...empty, same: 1 }), "1 indexed path across both copies.");
  const many = { ...empty, same: 20, differ: 220, only_here: 2, only_there: 1,
    changed: Array.from({ length: 200 }, (_, i) => ({ path: String(i), newer_here: null })), here: ["x", "y"], there: ["z"] };
  assert.equal(comparisonCoverage(many), "243 indexed paths across both copies. Showing 203 of 223 differences.");
});
