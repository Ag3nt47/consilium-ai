// One fresh CPU model context per installed Qwen trial request. Output is never rewritten.
import { createHash } from "node:crypto";
import { createReadStream, readFileSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const previous = process.argv[2];
const seed = Number(process.argv[3]);
const discussion = ["ballot", "proposal", "vote"].includes(previous);
if (process.platform !== "linux" || process.env.RUNNER_ENVIRONMENT !== "github-hosted" ||
    process.env.GITHUB_REPOSITORY !== "Ag3nt47/consilium-ai" || process.env.GITHUB_ACTIONS !== "true" ||
    (!discussion && !/^[1-8]$/.test(previous)) || !Number.isInteger(seed) || seed < 1 || seed > (discussion ? 12 : 9) || process.getuid() === 0) {
  throw new Error("Use the hosted Qwen trials.");
}

const messages = JSON.parse(readFileSync(0, "utf8"));
if (messages.length !== 2 || messages[0].role !== "system" || messages[1].role !== "user" ||
    messages.some(m => typeof m.content !== "string" || m.content.includes("<|im_"))) {
  throw new Error("Unexpected message envelope.");
}
const folder = resolve(process.env.RUNNER_TEMP, "evolution-runtime");
const weights = resolve(folder, "qwen.gguf");
if (statSync(weights).size !== 491400064) throw new Error("Unexpected model size.");
const sha = createHash("sha256");
for await (const part of createReadStream(weights)) sha.update(part);
if (sha.digest("hex") !== "1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32") {
  throw new Error("Expected the Qwen weights pinned in HANDOFF_TRIAL.md.");
}
const runtime = createRequire(resolve(folder, "package.json"));
const { getLlama, LlamaCompletion } = await import(pathToFileURL(runtime.resolve("node-llama-cpp")).href);
const llama = await getLlama({ gpu: false, build: "never", usePrebuiltBinaries: true, skipDownload: true, progressLogs: false });
const model = await llama.loadModel({ modelPath: weights, gpuLayers: 0 });
const contextSize = discussion ? 32768 : 4096;
const context = await model.createContext({ contextSize, threads: 2, batchSize: 256, sequences: 1 });
try {
  // Only one integer constant is editable. Permit any other valid width,
  // including regressions and earlier candidates. Never supply a preferred score.
  const choices = [..."12345678"].filter(number => number !== previous);
  const body = "\n@@FILE pack.py\n@@FIND\nWIDTH = " + previous + "\n@@WITH\nWIDTH = ";
  // The separate discussion task accepts a palette and column count.
  // Never replay an earlier answer or choose the ballot for the participant.
  const grammar = await llama.createGrammar({ grammar: previous === "vote"
    // Either participant or neither. The runtime receives no tally or desired choice.
    ? 'root ::= "VOTE: " [012] "\\nWHY: " word (" " word){0,11} "."\nword ::= [a-zA-Z]{1,16}\n'
    : discussion
    ? 'root ::= "I recommend a " ("blue" | "green" | "amber" | "red") " palette with " [1-9] " columns for the activity summary."\n'
    : [
    'root ::= "IDEA: " word (" " word){3,13} "." ' + JSON.stringify(body) + ' width "\\n@@END"',
    'word ::= [A-Za-z]{1,14}',
    "width ::= " + choices.map(c => JSON.stringify(c)).join(" | "),
  ].join("\n") + "\n" });
  const prompt = messages.map(m => "<|im_start|>" + m.role + "\n" + m.content + "<|im_end|>\n").join("") +
    "<|im_start|>assistant\n";
  const tokens = model.tokenize(prompt, true);
  if (tokens.length + 160 >= contextSize) throw new Error("Prompt would require truncation.");
  const completion = new LlamaCompletion({ contextSequence: context.getSequence() });
  let count = 0;
  const { response, metadata } = await completion.generateCompletionWithMeta(tokens, {
    grammar, temperature: previous === "ballot" ? 0 : 0.65, seed, maxTokens: 160, disableContextShift: true,
    onToken: part => { count += part.length; },
  });
  if (!count || metadata.stopReason !== "eogToken") throw new Error("Incomplete model answer.");
  const usage = { prompt_tokens: tokens.length, completion_tokens: count, total_tokens: tokens.length + count };
  console.log(JSON.stringify({ response, usage }));
} finally {
  await context.dispose();
  await model.dispose();
  await llama.dispose();
}
