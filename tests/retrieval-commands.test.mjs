import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const camel = (name) => name.replace(/_(\w)/g, (_, letter) => letter.toUpperCase());

/** The arguments an engine command takes from the window, by the names the window has to use. */
function wanted(rust, name) {
  const words = rust.match(new RegExp(`#\\[tauri::command\\]\\s*pub async fn ${name}\\(([\\s\\S]*?)\\) ->`))?.[1];
  assert.notEqual(words, undefined, `${name} is a command`);
  return words.split(/,(?![^<]*>)/).map((part) => part.trim()).filter((part) => part && !/^(?:state|window|app)\b/.test(part)).map((part) => camel(part.split(":")[0].trim())).sort();
}

test("the window calls each command with exactly the arguments the engine takes", () => {
  let checked = 0;
  for (const [folder, files] of [["library", ["library", "peer_library"]], ["proofs", ["proofs"]], ["rehearsal", ["rehearsal"]], ["speculation", ["speculation"]]]) {
    const window = read(`src/features/${folder}/api.ts`).replace("type In = { conversation: string | null; source: string };", "").replace(/\bIn &/g, "{ conversation: string; source: string } &");
    const rust = files.map((file) => read(`src-tauri/src/${file}.rs`)).join("\n");
    for (const [, args, name] of window.matchAll(/command<((?:\{[^}]*\}|object)(?: & \{[^}]*\})?), [^(]*\("(\w+)"/g)) {
      const given = [...args.matchAll(/(\w+): /g)].map(([, arg]) => arg).sort();
      assert.deepEqual(given, wanted(rust, name), name);
      checked += 1;
    }
    for (const [, name] of rust.matchAll(/#\[tauri::command\]\s*pub async fn (\w+)/g)) assert.match(window, new RegExp(`"${name}"`), `${name} is used`);
  }
  assert.equal(checked, 26);
  assert.deepEqual(wanted(read("src-tauri/src/library.rs"), "library_prepare"), ["conversation", "expected", "source"]);
});
