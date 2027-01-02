// One fresh inference process per installed Council request. The two roles share
// Qwen weights, but never a prompt history, context or cached completion.
import { createHash } from "node:crypto";
import { createReadStream, readFileSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const grammars = {
  plan: [
    'root ::= "FILES: palette.txt\\nPROPOSAL: " word (" " word){3,16} "."',
    "word ::= [A-Za-z]{1,14}",
  ],
  edit: [
    'root ::= "@@FILE palette.txt\\n@@FIND\\nshade=jade\\n@@WITH\\nshade=" ("blue" | "cyan" | "navy") "\\n@@END"',
  ],
  // Either verdict is admissible. Never turn a rejection into an approval.
  review: ['root ::= "REVIEW: " ("pass" | "fix")'],
};

const mode = process.argv[2];
if (process.platform !== "linux" || process.env.RUNNER_ENVIRONMENT !== "github-hosted" ||
    process.env.GITHUB_REPOSITORY !== "Ag3nt47/consilium-ai" || process.env.GITHUB_ACTIONS !== "true" ||
    !Object.hasOwn(grammars, mode) || process.getuid() === 0) throw new Error("Use the hosted proposal trial.");

const messages = JSON.parse(readFileSync(0, "utf8"));
if (messages.length !== 2 || messages[0].role !== "system" || messages[1].role !== "user" ||
    messages.some(m => typeof m.content !== "string" || m.content.includes("<|im_"))) {
  throw new Error("Unexpected message envelope.");
}
const folder = resolve(process.env.RUNNER_TEMP, "proposal-runtime");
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
const context = await model.createContext({ contextSize: 4096, threads: 2, batchSize: 256, sequences: 1 });
try {
  const grammar = await llama.createGrammar({ grammar: grammars[mode].join("\n") + "\n" });
  const prompt = messages.map(m => "<|im_start|>" + m.role + "\n" + m.content + "<|im_end|>\n").join("") +
    "<|im_start|>assistant\n";
  const tokens = model.tokenize(prompt, true);
  if (tokens.length + 160 >= 4096) throw new Error("Prompt would require truncation.");
  const completion = new LlamaCompletion({ contextSequence: context.getSequence() });
  let count = 0;
  const { response, metadata } = await completion.generateCompletionWithMeta(tokens, {
    grammar, temperature: 0, seed: 42, maxTokens: 160, disableContextShift: true,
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
