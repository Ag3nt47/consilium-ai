import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

test("the favourite local AI carries a small gold star on its council box", () => {
  const app = read("src/App.tsx");
  const css = read("src/styles.css");
  // The star sits beside the status dot, so it never takes room from the AI's name. It is the
  // dot's neighbour, not its child: a working or frozen dot pulses, and the star must not.
  assert.match(app, /localPriority\?\.favorite \? \([\s\S]{0,400}<span className="dot-slot">\s*<span className=\{`dot \$\{dotClass\}`\} \/>\s*<span className="agent-favorite-star"/);
  assert.doesNotMatch(app, /<span className=\{`dot \$\{dotClass\}`\}>/);
  assert.match(app, /Favorite local AI: started first when the cloud AIs run out/);
  assert.match(css, /\.agent-favorite-star \{\s*color: #f2b90f;/);
  assert.match(css, /\.dot-slot > \.agent-favorite-star \{\s*position: absolute;/);
  // The same gold in every theme: no theme overrides it.
  assert.doesNotMatch(css, /\[data-theme="[a-z0-9]+"\][^{]*\.agent-favorite-star/);
});

test("the Local AIs dialog can scan installed models and make the best one the favourite", () => {
  const dialog = read("src/LocalAiPreferences.tsx");
  const app = read("src/App.tsx");
  const api = read("src/api.ts");
  const demo = read("src/demo.ts");
  const lib = read("src-tauri/src/lib.rs");
  assert.match(dialog, /Scan installed models/);
  assert.match(dialog, /candidate\.in_council \? "Make favorite" : "Add as favorite"/);
  // What was measured is said either way: a card that was found, a Mac's shared chip, or none.
  assert.match(dialog, /A graphics card with \$\{gigabytes\(report\.machine\.gpu_memory_mb\)\} was found and counted\./);
  assert.match(dialog, /This Mac's graphics chip shares that memory and was counted\./);
  assert.match(dialog, /No graphics card was measured: NVIDIA cards are read on every system and AMD cards on Linux\./);
  // Reachable with no local AI in the council yet: that is when unused models matter most.
  assert.match(app, /\{council && \(\s*<button\s+type="button"\s+className="link local-ai-preferences-trigger"/);
  for (const [call, command] of [["scoutLocalModels", "scout_local_models"], ["adoptLocalModel", "adopt_local_model"]]) {
    assert.match(api, new RegExp(`${call}: .*invoke<[^>]+>\\("${command}"`));
    assert.match(demo, new RegExp(`${call}: async`));
    assert.match(lib, new RegExp(`^\\s+${command},$`, "m"));
  }
});
