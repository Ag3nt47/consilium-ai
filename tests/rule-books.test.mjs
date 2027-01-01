import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

test("every rule book in docs/rulebooks ships inside the app", () => {
  const engine = read("src-tauri/src/rulebooks.rs");
  const files = readdirSync(new URL("../docs/rulebooks/", import.meta.url)).filter((file) => file.endsWith(".md")).sort();
  assert.ok(files.length >= 15, `${files.length} rule books`);
  const shipped = [...engine.matchAll(/^\s+book!\("([a-z0-9-]+)"\),$/gm)].map((match) => `${match[1]}.md`);
  assert.deepEqual(shipped, files, "BUILT_IN lists every file, by name");
  // A rule book keeps Unix line ends on every system that builds the app, so its digest is the same.
  assert.match(read(".gitattributes"), /^docs\/rulebooks\/\*\.md text eol=lf$/m);
  for (const file of files) {
    const text = read(`docs/rulebooks/${file}`);
    assert.match(text, /^# .+\n\n.+\nKeywords: .+\n/, `${file} opens with a title, one line and its keywords`);
    assert.match(text, /\n## Checklist\n\n- /, `${file} has a checklist`);
    assert.match(text, /\n## Rules\n/, `${file} has its rules`);
    assert.doesNotMatch(text, /\r/, `${file} has Unix line ends`);
  }
});

test("Settings opens a Rule books menu of its own, with an editor", () => {
  const app = read("src/App.tsx");
  const dialog = read("src/RuleBooks.tsx") + read("src/RuleBookReview.tsx");
  const css = read("src/styles.css");
  assert.match(app, /<div className="section-label">Rule books<\/div>[\s\S]{0,600}aria-haspopup="dialog" onClick=\{\(\) => setShowRuleBooks\(true\)\}>Rule books…<\/button>/);
  assert.match(app, /\{showRuleBooks && <RuleBooks conversation=\{current\} onClose=\{\(\) => setShowRuleBooks\(false\)\} \/>\}/);
  // Settings waits underneath and is there again when the menu closes.
  assert.match(app, /\{showSettings && !showRuleBooks && \(/);
  assert.match(dialog, /role="dialog"\s+aria-modal="true"/);
  assert.match(dialog, /<textarea[\s\S]{0,200}className="memory-editor rule-book-text"/);
  for (const action of ["Save", "Undo changes", "Compare with shipped version", "Restore shipped version", "Delete", "New rule book", "Ask it now"]) {
    assert.ok(dialog.includes(`>${action}<`) || dialog.includes(`${action}\n`) || dialog.includes(`"${action}"`), action);
  }
  // Unsaved text is never dropped silently: switching rule book, starting a new one and closing all ask.
  assert.match(dialog, /if \(dirty\) setPending\(next\);\s+else carryOut\(next\);/);
  assert.match(dialog, /has changes that are not saved\./);
  assert.match(dialog, />Discard<\/button>[\s\S]{0,200}>Keep editing<\/button>/);
  // A shipped rule book is restored, never deleted; one that was added can be deleted.
  assert.match(dialog, /book\?\.built_in && \(book\.edited \|\| shipped !== null\)/);
  assert.match(dialog, /book && !book\.built_in && \(/);
  // The name rule is the engine's.
  assert.match(dialog, /\/\^\[a-z0-9\]\[a-z0-9-\]\{0,47\}\$\//);
  assert.match(read("src-tauri/src/rulebooks.rs"), /const MAX_NAME_CHARS: usize = 48;/);
  assert.match(css, /\.modal\.rule-books \{/);
  assert.match(css, /@media \(max-width: 760px\) \{\s+\.modal\.rule-books \{/);
});

test("every Rule books action reaches the app, and the browser demo answers it", () => {
  const api = read("src/api.ts");
  const demo = read("src/demo.ts");
  const lib = read("src-tauri/src/lib.rs");
  const dialog = read("src/RuleBooks.tsx");
  for (const [call, command] of [
    ["listRuleBooks", "list_rule_books"],
    ["readRuleBook", "read_rule_book"],
    ["saveRuleBook", "save_rule_book"],
    ["restoreRuleBook", "restore_rule_book"],
    ["deleteRuleBook", "delete_rule_book"],
    ["setRuleBookOn", "set_rule_book_on"],
    ["setRuleBooksAudience", "set_rule_books_audience"],
    ["setRuleBooksDepth", "set_rule_books_depth"],
    ["checkRuleBooks", "check_rule_books"],
  ]) {
    assert.match(api, new RegExp(`${call}: .*invoke<[^(]+>\\("${command}"`), call);
    assert.match(demo, new RegExp(`${call}: async`), `${call} in the demo`);
    assert.match(lib, new RegExp(`^\\s+${command},$`, "m"), `${command} registered`);
    assert.match(lib, new RegExp(`fn ${command}\\(`), `${command} defined`);
    assert.match(dialog, new RegExp(`api\\.${call}\\(`), `${call} used`);
  }
  // The person's own save is recorded as theirs; an AI's goes through the engine with its name.
  assert.match(lib, /rulebooks::save\(&rulebooks::library_dir\(&state\.engine\.data\), name\.trim\(\), &text, "you"\)/);
});

test("every local AI is asked the rule-book check wherever it comes online", () => {
  const lib = read("src-tauri/src/lib.rs");
  const council = read("src-tauri/src/council.rs");
  const health = read("src-tauri/src/local_health.rs");
  const engine = read("src-tauri/src/engine.rs");
  // Switched on by the person.
  assert.match(lib, /if matches!\(&result, Ok\(report\) if report\.state == "on"\) \{[\s\S]{0,500}rulebooks::confirm_online\(&id, &dir\)\.await/);
  // Switched on by Consilium when the cloud AIs cannot answer.
  assert.match(council, /localpower::turn_on_for_fallback\(&id\)\.await/);
  assert.match(council, /result = s\.host\.power_on_local\(a\.id\)[\s\S]{0,1400}confirm_rule_books\(&s, a\);/);
  assert.match(read("src-tauri/src/localpower.rs"), /if fallback \{\s+crate::auto_power::global\(\)\.claim\(id\);/);
  assert.match(engine, /fn rulebook_check\([\s\S]{0,300}!agents::is_local\(agent\)/);
  // Switched on by a council member, and on request for any local model.
  assert.match(health, /found\.runs\(\) && !answering\(busy, &id\)[\s\S]{0,240}crate::rulebooks::confirm_online\(&id, &dir\)\.await/);
  assert.match(health, /\("rules" \| "rulebooks" \| "rule-books", Some\(id\)\) => Directive::Rules\(id\)/);
  assert.match(read("src-tauri/src/rulebooks.rs"), /pub async fn confirm_online\([\s\S]{0,350}localpower::is_powered_off\(id\)/);
  // The model is counted as at work while it is asked, so nothing switches it off mid-answer.
  for (const source of [lib, engine, health]) assert.match(source, /let _asking = (crate::)?auto_power::global\(\)\.busy\(/);
});
