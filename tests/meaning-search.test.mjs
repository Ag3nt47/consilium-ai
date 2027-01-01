import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import {
  MEANING_SHOWN, canAsk, coverageNote, modelChoices, progressText, similarHits, similarRows, sizeWords,
} from "../src/meaning-search.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8").replaceAll("\r\n", "\n");
const status = (over = {}) => ({
  on: true, server: "http://127.0.0.1:11434", model: "m", phase: "ready", note: "", indexed: 1840, total: 1840, left_out: 0, skipped: 0,
  bytes: 2_024_000, cap_bytes: 67_108_864, ...over,
});
const hit = (event, conversation = "a") => ({ conversation, title: "T", event, sender: "human", ts: 1, snippet: "s" });

test("a message already shown as a word match is not shown twice, and the list has an end", () => {
  const words = { groups: [{ conversation: "a", hits: [{ event: "1" }, { event: "3" }] }], messages: 2, partial: false };
  const found = { hits: [hit("1"), hit("2"), hit("3"), hit("4", "b")], status: status(), problem: null };
  assert.deepEqual(similarHits(found, words).map((h) => h.event), ["2", "4"]);
  assert.deepEqual(similarRows(similarHits(found, words)), [
    { kind: "message", conversation: "a", event: "2" }, { kind: "message", conversation: "b", event: "4" },
  ]);
  assert.deepEqual(similarHits(null, words), []);
  assert.equal(similarHits(found, null).length, 4);
  assert.equal(similarHits({ hits: Array.from({ length: 20 }, (_, n) => hit(String(n))) }, null).length, MEANING_SHOWN);
});

test("the text says how much is indexed while the index is unfinished or full", () => {
  assert.equal(coverageNote(status()), "");
  assert.equal(coverageNote(status({ total: 0, indexed: 0 })), "");
  assert.equal(coverageNote(null), "");
  assert.match(coverageNote(status({ phase: "reading", total: 0, indexed: 40 })), /still checking which messages are indexed/);
  assert.equal(coverageNote(status({ indexed: 1210 })), "1,210 of 1,840 messages are indexed so far, so this list may miss some.");
  assert.equal(coverageNote(status({ indexed: 1000, left_out: 840 })), "The index is as large as it may get: the oldest 840 messages are not in it.");
  assert.match(coverageNote(status({ indexed: 900, left_out: 840 })), /900 of 1,840 messages are indexed so far.*oldest 840 messages/);
});

test("a ready index can still miss text in a message counted as indexed", () => {
  // Same counts as the scripted server in a_text_the_model_will_not_take_is_shortened_or_left_out_once.
  const ready = status({ indexed: 3, total: 3, skipped: 1 });
  const warning = "The model skipped text in 1 message. Search by meaning may miss matches.";
  assert.equal(coverageNote(ready), warning);
  assert.equal(progressText(ready), `Ready: 3 of 3 messages indexed, 2.0 MB on disk. ${warning}`);
});

test("Settings and results distinguish skipped text from pending and oldest messages", () => {
  const partial = status({ phase: "indexing", total: 10, indexed: 5, skipped: 2, left_out: 3 });
  const limits = "The index is as large as it may get: the oldest 3 messages are not in it. The model skipped text in 2 messages. Search by meaning may miss matches.";
  assert.equal(coverageNote(partial), `5 of 10 messages are indexed so far, so this list may miss some. ${limits}`);
  for (const phase of ["indexing", "waiting", "paused", "problem"]) {
    const text = progressText({ ...partial, phase, note: "busy" });
    assert.ok(text.endsWith(limits), text);
    assert.equal(text.match(/5 of 10/g)?.length, 1);
  }
  assert.equal(progressText({ ...partial, phase: "off", on: false }), "Off.");
  assert.doesNotMatch(progressText({ ...partial, phase: "no_model", model: "" }), /skipped|oldest/);
});

test("each state of the indexing has its own plain words", () => {
  assert.equal(progressText(status()), "Ready: 1,840 of 1,840 messages indexed, 2.0 MB on disk.");
  assert.match(progressText(status({ phase: "no_model", model: "" })), /nothing is indexed and nothing is sent/);
  assert.equal(progressText(status({ phase: "waiting", indexed: 5, note: "a local AI to finish answering" })), "5 of 1,840 messages indexed. Waiting for a local AI to finish answering.");
  assert.match(progressText(status({ phase: "problem", note: "Nothing answered." })), /will try again by itself: Nothing answered\.$/);
  const phases = read("src-tauri/src/meaning.rs").match(/pub enum Phase \{([\s\S]*?)\n\}/)[1].match(/^ {4}[A-Z]\w+,/gm)
    .map((line) => line.trim().replace(",", "").replace(/(?!^)[A-Z]/g, (letter) => `_${letter}`).toLowerCase());
  assert.equal(phases.length, 8);
  const texts = new Set(phases.map((phase) => progressText(status({ phase, indexed: 5, note: "x" }))));
  assert.equal(texts.size, phases.length, "a new phase needs words of its own");
  assert.deepEqual([sizeWords(0), sizeWords(2_500_000), sizeWords(65_600_000)], ["less than 0.1 MB", "2.5 MB", "66 MB"]);
  assert.deepEqual([canAsk(null), canAsk(status({ on: false })), canAsk(status({ model: "" })), canAsk(status())], [false, false, false, true]);
  const { known, unsure } = modelChoices([{ server: "s", program: "p", model: "a", known: true }, { server: "s", program: "p", model: "b", known: false }]);
  assert.deepEqual([known.map((m) => m.key), unsure.map((m) => m.key)], [["s a"], ["s b"]]);
});

test("search by meaning is off by default and wired from the switch to the backend and the demo", () => {
  const config = read("src-tauri/src/config.rs");
  assert.match(config, /#\[serde\(default\)\]\s+pub meaning_search: bool,/);
  assert.match(config, /meaning_search: false,\s+meaning_server: String::new\(\),\s+meaning_model: String::new\(\),/);
  for (const [call, command] of [
    ["searchByMeaning", "search_by_meaning"], ["meaningStatus", "meaning_status"], ["setMeaningSearch", "set_meaning_search"],
    ["findMeaningModels", "find_meaning_models"], ["chooseMeaningModel", "choose_meaning_model"],
    ["pauseMeaningIndex", "pause_meaning_index"], ["deleteMeaningIndex", "delete_meaning_index"],
  ]) {
    assert.match(read("src/api.ts"), new RegExp(`${call}: .*invoke<[^>]+>\\("${command}"`));
    assert.match(read("src/demo.ts"), new RegExp(`${call}: async`));
    assert.match(read("src-tauri/src/lib.rs"), new RegExp(`^\\s+${command},$`, "m"));
  }
  assert.match(read("src/App.tsx"), /<MeaningSearchSettings\s+on=\{council\?\.meaning_search \?\? false\}/);
  const panel = read("src/MeaningSearch.tsx");
  for (const words of ["Off unless you turn it on.", "Similar in meaning", "Delete the index", "Keep the index"]) assert.ok(panel.includes(words), words);
  assert.match(panel, /never to a cloud AI, never to a linked computer/);
  assert.match(panel, /Consilium does not download\s+one/);
  assert.match(panel, /if \(!status\?\.on\) return null;/, "with the switch off the search panel is as it was");
  assert.ok(!panel.match(/score|\bpercent|toFixed/i), "no made-up likeness is shown");
});

test("the index and the text stay on this computer", () => {
  const embed = read("src-tauri/src/meaning_embed.rs").split("#[cfg(test)]")[0];
  const code = read("src-tauri/src/meaning.rs").split("#[cfg(test)]")[0];
  const index = read("src-tauri/src/meaning_index.rs");
  // One place makes the client, without a proxy or redirects, and one place makes the requests.
  assert.equal(embed.match(/reqwest::Client::builder\(\)/g).length, 1);
  assert.match(embed, /\.no_proxy\(\)\s+\.redirect\(reqwest::redirect::Policy::none\(\)\)\s+\.resolve_to_addrs\("localhost", &here\)/);
  assert.match(embed, /pub fn new\(server: &str, model: &str\)[^{]*\{\s+Ok\(Embedder \{ server: check_server\(server\)\?/);
  assert.ok(!(code + index).match(/reqwest|TcpStream|\.post\(|\.get\(&?format/), "only meaning_embed talks to a server");
  // No sync, export or AI transport sees the index. The mentor can ask only for a position
  // in a list of already reviewed lessons, through a read-only memory lookup.
  const sources = readdirSync(new URL("../src-tauri/src/", import.meta.url), { recursive: true }).map(String)
    .filter((name) => name.endsWith(".rs")).map((name) => name.replaceAll("\\", "/"));
  const users = sources.filter((name) => /\bmeaning(_embed|_index)?::|meaning-index/.test(read(`src-tauri/src/${name}`))).sort();
  assert.deepEqual(users, ["lib.rs", "meaning.rs", "meaning_embed.rs", "meaning_tests.rs", "mentor.rs", "store.rs"]);
  const lessons = read("src-tauri/src/meaning_lessons.rs").split("#[cfg(test)]")[0];
  const mentor = read("src-tauri/src/mentor.rs");
  assert.deepEqual(mentor.match(/\bmeaning(?:_embed|_index)?::\w+/g), ["meaning::lessons"]);
  assert.match(mentor, /if !ask\.local \|\| ask\.reviewing/);
  assert.match(lessons, /pub\(crate\) fn best\([^)]*\) -> Option<usize>/);
  assert.match(lessons, /service\.state\.try_lock\(\)/);
  assert.doesNotMatch(lessons, /reqwest|TcpStream|\bembed(?:der)?\b|\bfs::|\.add\(|\.write\(|\.send\(|\.search\(|\.await|peer_sync|link::|prompt::|bridge::|signal_|send_to|\.append\(/i);
  assert.deepEqual(read("src-tauri/src/store.rs").match(/crate::meaning::\w+/g), ["crate::meaning::deleted_something", "crate::meaning::deleted_something"]);
  assert.ok(!(code + embed + index).match(/peer_sync|link::|prompt::|bridge::|signal_|send_to|\.append\(&?[a-z_.]+, "/), "its own code sends nothing on and writes no message");
  assert.match(code, /folder: data\.join\("meaning-index"\)/);
});
