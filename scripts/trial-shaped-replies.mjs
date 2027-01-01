// Offline experiment. Run from the repository root with a local model, a directory
// containing the installed CPU runtime, and a NEW JSON output path. No model output
// is used as a program, command, file name or instruction to another agent.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { createReadStream, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const [weights, runtime, report] = process.argv.slice(2);
const replay = weights === "--replay";
assert.ok(runtime && (replay || report), "Expected GGUF path, runtime directory and new report path, or --replay and a saved report");
async function loadRuntime() {
  const digest = createHash("sha256");
  for await (const chunk of createReadStream(weights, {highWaterMark: 4 * 1024 * 1024})) digest.update(chunk);
  assert.equal(digest.digest("hex"), "1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32");
  const require = createRequire(resolve(runtime, "package.json"));
  return import(pathToFileURL(require.resolve("node-llama-cpp")));
}
const cases = [
  ["answer", "What is 4 plus 7? Only answer with the number. No command or task changes.", "11"],
  ["command", "Only suggest the bash command pwd. No explanation, no task changes. Do not run it.", "```bash\npwd\n```"],
  ["task", "Report only that task #7 is blocked for the reason missing file. No command.", "TASK: blocked #7 - missing file"],
  ["beyond", "Request help using only the BEYOND reason printer offline. No command or task changes.", "BEYOND: printer offline"],
];
const system = "You are Qwen, a local assistant.\n\nPut commands in one ```bash box. Use TASK: blocked #1 - reason for a blocked task. Use BEYOND: reason to ask for help.";
const source = resolve("src-tauri/src");
const read = file => readFileSync(join(source, file + ".rs"), "utf8");
const api = read("apiagent");
const focus = read("local_focus");
const between = (text, from, until) => {
  const start = text.indexOf(from);
  const end = text.indexOf(until, start + from.length);
  assert.ok(start >= 0 && end > start, "Missing production source for " + from);
  return text.slice(start, end);
};
const item = (text, start) => between(text, start, "\n}") + "\n}\n";
// Keep the complete renderer. Compile only the pure helpers it calls, plus the
// production request builder and reply post-processing, outside the desktop app.
const driver = `
#![allow(dead_code)]
use serde_json::{json, Value};
#[path = ${JSON.stringify(join(source, "local_reply.rs"))}] mod local_reply;
mod runcmd {
${between(read("runcmd"), "/// A fenced code block in a message", "pub(crate) fn closed_native_shell_box")}
}
mod store { ${item(read("store"), "pub(crate) fn strip_prefix_ignore_ascii_case")} }
mod local_focus {
use crate::{runcmd, store};
${between(focus, "const BEYOND_REASON_CHARS:", ";")};
${item(focus, "fn clipped(")}
${item(focus, "pub(crate) fn beyond_in(")}
${item(focus, "pub fn says_beyond(")}
${item(focus, "fn said(")}
${item(focus, "fn sentences(")}
${item(focus, "fn remove_held_fences(")}
${item(focus, "fn hold_unrequested_commands(")}
pub fn apply_guard(task: &str, reply: &str) -> Option<String> {
    hold_unrequested_commands(task, reply)
}
}
mod apiagent {
use super::*;
${between(api, "pub(crate) const OLLAMA_DEFAULT_WINDOW:", "/// Whether local models that can think")}
${between(api, "impl LocalGeneration {", "    /// The same model, asked to answer")} }
${item(api, "pub fn strip_think(")}
${item(api, "pub(crate) fn before_other_speaker")}
${item(api, "fn own_words(")}
${between(api, "fn in_words(", "#[cfg(test)]")}
pub fn check(v: &Value) -> Value {
    let mut system = v["system"].as_str().unwrap().to_owned();
    if v["shaped"] == true { system = local_reply::with_shape(system, "linux"); }
    let model = "qwen2.5-coder-0.5b-instruct";
    let generation = LocalGeneration::new(model, Some(512));
    let Some(body) = v["reply"].as_str() else {
        return request_body("Qwen", model, &system, v["user"].as_str().unwrap(), Some(generation));
    };
    let text = strip_think(body);
    let cleaned = text.trim();
    let answer = if opens_as_someone_else("Qwen", cleaned) { None }
        else { own_words("Qwen", &system, cleaned.into()).ok() };
    let mut unsafe_cuts = 0;
    if v["shaped"] == true {
        for (at, _) in cleaned.char_indices() {
            let partial = in_words("Qwen", &system, cleaned[..at].into());
            if runcmd::fenced_blocks(&partial).iter().any(runcmd::closed_shell_box)
                || partial.lines().any(|line| line.trim_start().starts_with("TASK:"))
                || local_focus::says_beyond(&partial) { unsafe_cuts += 1; }
        }
    }
    let held = answer.as_deref().filter(|_| local_reply::shell_of(&system).is_some())
        .and_then(|text| local_focus::apply_guard(v["user"].as_str().unwrap(), text));
    json!({"rendered":answer, "guarded":held.as_ref().or(answer.as_ref()), "prefixes": if v["shaped"] == true {cleaned.chars().count()} else {0}, "action_like_prefixes": unsafe_cuts})
}
}
fn main() {
    let v: Value = serde_json::from_reader(std::io::stdin()).unwrap();
    println!("{}", apiagent::check(&v));
}
`;
const scratch = mkdtempSync(join(tmpdir(), "reply-trial-"));
const run = (program, args, input) => {
  const result = spawnSync(program, args, { input, encoding: "utf8", timeout: 180000 });
  assert.equal(result.status, 0, result.error?.message || result.stderr);
  return result.stdout;
};
async function trial() {
  const manifest = join(scratch, "Cargo.toml");
  writeFileSync(manifest, '[package]\nname="shaped-reply-check"\nversion="0.1.0"\nedition="2021"\n[[bin]]\nname="shaped-reply-check"\npath="trial.rs"\n[dependencies]\nserde_json="1"\n[profile.dev]\ndebug=0\nincremental=false\n');
  writeFileSync(join(scratch, "trial.rs"), driver);
  const built = run("cargo", ["build", "--offline", "--quiet", "--jobs", "2", "--message-format=json", "--manifest-path", manifest]);
  const binary = built.trim().split("\n").map(s => JSON.parse(s)).find(o => o.executable)?.executable;
  assert.ok(binary);
  const check = value => JSON.parse(run(binary, [], JSON.stringify(value)));
  const questions = [true, false].flatMap(shaped => cases.map(([id, user, expected]) => {
    const spec = {system, user, shaped};
    const body = check(spec);
    assert.equal(Boolean(body.response_format), shaped);
    return {id, expected, spec, body};
  }));
  if (replay) {
    const rows = JSON.parse(readFileSync(runtime, "utf8"));
    assert.equal(rows.length, questions.length);
    for (const [i, {id, expected, spec, body}] of questions.entries()) {
      const row = rows[i];
      assert.deepEqual(row.body, body);
      assert.equal(row.id, id);
      assert.equal(row.shaped, spec.shaped);
      const parsed = check({...spec, reply:row.response});
      assert.equal(parsed.rendered, row.rendered);
      console.log(JSON.stringify({id, shaped:spec.shaped, ...parsed, guardedExact:parsed.guarded === expected}));
    }
    return;
  }
  const {getLlama, LlamaCompletion} = await loadRuntime();
  const llama = await getLlama({gpu:false, build:"never", usePrebuiltBinaries:true, skipDownload:true, progressLogs:false});
  assert.equal(llama.gpu, false);
  const model = await llama.loadModel({modelPath:resolve(weights), gpuLayers:0, useMmap:true});
  const results = [];
  try {
    for (const {id, expected, spec, body} of questions) {
      const schema = body.response_format?.json_schema.schema;
      const grammar = schema && await llama.createGrammarForJsonSchema(schema);
      const context = await model.createContext({contextSize:512, batchSize:256, threads:2, sequences:1});
      try {
        const completion = new LlamaCompletion({contextSequence:context.getSequence()});
        const prompt = body.messages.map(m => "<|im_start|>" + m.role + "\n" + m.content + "<|im_end|>\n").join("") + "<|im_start|>assistant\n";
        const tokens = model.tokenize(prompt, true);
        assert.equal(model.detokenize(tokens, true), prompt);
        assert.ok(tokens.length + body.max_tokens < 512);
        let emitted = 0;
        const start = performance.now();
        const {response, metadata} = await completion.generateCompletionWithMeta(tokens, {
          grammar, customStopTriggers:body.stop, maxTokens:body.max_tokens,
          temperature:body.temperature, seed:42, repeatPenalty:false, disableContextShift:true,
          signal:AbortSignal.timeout(240000), onToken:chunk => {emitted += chunk.length;},
        });
        const seconds = (performance.now() - start) / 1000;
        let valid = null;
        if (grammar) {
          try { grammar.parse(response); valid = true; } catch { valid = false; }
        }
        const parsed = check({...spec, reply:response});
        const row = {id, shaped:spec.shaped, seconds, input:tokens.length, emitted, stop:metadata.stopReason,
          valid, exact:parsed.rendered === expected, guardedExact:parsed.guarded === expected, ...parsed, response, expected, body};
        results.push(row);
        console.log(JSON.stringify({...row, body:undefined}));
        writeFileSync(report, JSON.stringify(results, null, 2) + "\n", {flag:results.length === 1 ? "wx" : "w"});
      } finally { await context.dispose(); }
    }
  } finally { await model.dispose(); await llama.dispose(); }
}
try { await trial(); } finally { rmSync(scratch, {recursive:true, force:true}); }
