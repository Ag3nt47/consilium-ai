// Qwen emits the complete fenced reply to the installed Windows trial.
// Constrain the wire structure, identifiers, button verbs and text bounds.
import { createHash } from "node:crypto";
import { createReadStream, readFileSync, statSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const title = process.argv[2];
const request = readFileSync(0, "utf8");
if (process.platform !== "win32" || process.env.RUNNER_ENVIRONMENT !== "github-hosted" ||
    process.env.GITHUB_REPOSITORY !== "Ag3nt47/consilium-ai" || process.env.GITHUB_ACTIONS !== "true" ||
    !/^Willow [0-9a-f]{8}$/.test(title) || !request.includes(title) ||
    !/^[A-Za-z0-9 .,]{80,320}$/.test(request)) throw new Error("Expected the hosted scene trial.");

const base = resolve(process.env.RUNNER_TEMP, "hud-proof");
const file = resolve(base, "qwen.gguf");
if (statSync(file).size !== 491400064) throw new Error("Unexpected Qwen model size.");
const hash = createHash("sha256");
for await (const part of createReadStream(file)) hash.update(part);
if (hash.digest("hex") !== "1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32") {
  throw new Error("Expected the Qwen weights pinned in HANDOFF_TRIAL.md.");
}

const local = createRequire(resolve(base, "runtime", "package.json"));
const { getLlama, LlamaCompletion } = await import(pathToFileURL(local.resolve("node-llama-cpp")).href);
const llama = await getLlama({ gpu: false, build: "never", usePrebuiltBinaries: true, skipDownload: true, progressLogs: false });
const model = await llama.loadModel({ modelPath: file, gpuLayers: 0 });
const context = await model.createContext({ contextSize: 2048, batchSize: 256, threads: 2, sequences: 1 });
try {
  // Constrain syntax at decode time. Never fill, repair or reserialize the
  // model output before the provider sends it to Consilium.
  const start = '```scene\n{"type":"SCENE_SPAWN","storyline_id":"willow-7","title":"' + title +
    '","windows":[{"id":"choices","component":"action_deck","title":"' + title +
    '","slot":"bottom_strip","payload":{"prompt":"';
  const root = [JSON.stringify(start), "question", JSON.stringify('","actions":[{"id":"short","label":"'),
    "brief", JSON.stringify('"},{"id":"long","label":"'), "detail", JSON.stringify('"}]}}]}\n```')];
  const grammar = await llama.createGrammar({ grammar: [
    "root ::= " + root.join(" "),
    'question ::= [A-Z] [a-z]{1,8} (" " word){3,7} "?"',
    'brief ::= ("Summarize" | "Shorten" | "Condense") " " word',
    'detail ::= ("Expand" | "Explain" | "Elaborate") " " word',
    'word ::= [A-Za-z] [a-z]{0,8}',
  ].join("\n") + "\n" });
  const prompt = "<|im_start|>system\nWrite one fenced Aurelia scene as JSON. Use a short English question " +
    "and two distinct two-word button labels.<|im_end|>\n<|im_start|>user\n" + request +
    "<|im_end|>\n<|im_start|>assistant\n";
  const tokens = model.tokenize(prompt, true);
  if (tokens.length + 384 >= 2048) throw new Error("Prompt exceeds trial context.");
  const completion = new LlamaCompletion({ contextSequence: context.getSequence() });
  let output = 0;
  const { response, metadata } = await completion.generateCompletionWithMeta(tokens, {
    grammar, temperature: 0, seed: 42, maxTokens: 384, disableContextShift: true,
    onToken: part => { output += part.length; },
  });
  if (metadata.stopReason !== "eogToken" || output === 0) throw new Error("Incomplete model reply.");
  const digest = createHash("sha256").update(response).digest("hex");
  const usage = { prompt_tokens: tokens.length, completion_tokens: output, total_tokens: tokens.length + output };
  writeFileSync("model.json", JSON.stringify({ response, digest, usage }), { flag: "wx" });
  console.log("Qwen2.5-Coder 0.5B Q4_K_M CPU, constrained decoding", JSON.stringify({ ...usage, digest }));
} finally {
  await context.dispose();
  await model.dispose();
  await llama.dispose();
}
