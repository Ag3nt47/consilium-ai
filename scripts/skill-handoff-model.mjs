// One fresh CPU model context per installed Qwen trial request. Output is never rewritten.
import { createHash } from "node:crypto";
import { createReadStream, readFileSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

// Only the completion is constrained. The full request comes from the installed app.
if (process.platform !== "linux" || process.env.RUNNER_ENVIRONMENT !== "github-hosted" ||
    process.env.GITHUB_REPOSITORY !== "Ag3nt47/consilium-ai" || process.env.GITHUB_ACTIONS !== "true" ||
    process.getuid() === 0) throw new Error("Use the hosted handoff trial.");
const messages = JSON.parse(readFileSync(0, "utf8"));
if (!Array.isArray(messages) || messages.length !== 2 ||
    messages.some(m => !["system", "user", "assistant"].includes(m.role) || typeof m.content !== "string" ||
      m.content.includes("<|im_"))) throw new Error("Unexpected model message envelope.");
const folder = resolve(process.env.RUNNER_TEMP, "skill-handoff-runtime");
const weights = resolve(folder, "qwen.gguf");
if (statSync(weights).size !== 491400064) throw new Error("Unexpected model size.");
const sha = createHash("sha256");
for await (const part of createReadStream(weights)) sha.update(part);
if (sha.digest("hex") !== "1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32") throw new Error("Unexpected Qwen digest.");
const runtime = createRequire(resolve(folder, "package.json"));
const { getLlama, LlamaCompletion } = await import(pathToFileURL(runtime.resolve("node-llama-cpp")).href);
const llama = await getLlama({ gpu: false, build: "never", usePrebuiltBinaries: true, skipDownload: true, progressLogs: false });
const model = await llama.loadModel({ modelPath: weights, gpuLayers: 0 });
const contextSize = 32768;
const context = await model.createContext({ contextSize, threads: 2, batchSize: 256, sequences: 1 });
try {
  // These responses exercise transport and storage, not unrestricted comprehension.
  const choices = ["BIRCH-91", "The label is BIRCH-91."];
  const grammar = await llama.createGrammar({grammar: "root ::= " + choices.map(c => JSON.stringify(c)).join(" | ") + "\n"});
  const prompt = messages.map(m => "<|im_start|>" + m.role + "\n" + m.content + "<|im_end|>\n").join("") + "<|im_start|>assistant\n";
  const tokens = model.tokenize(prompt, true);
  if (tokens.length + 32 >= contextSize) throw new Error("Prompt would require truncation.");
  const completion = new LlamaCompletion({ contextSequence: context.getSequence() });
  let count = 0;
  const { response, metadata } = await completion.generateCompletionWithMeta(tokens, {
    grammar, temperature: 0.25, seed: 42,
    maxTokens: 32, disableContextShift: true, onToken: part => { count += part.length; },
  });
  if (!count || metadata.stopReason !== "eogToken" || !choices.includes(response)) throw new Error("Incomplete model answer.");
  console.log(JSON.stringify({ response, usage: {prompt_tokens: tokens.length, completion_tokens: count, total_tokens: tokens.length + count} }));
} finally {
  await context.dispose(); await model.dispose(); await llama.dispose();
}
