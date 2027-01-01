// Optional CPU trial. No project files, commands, network or automatic grading by AI.
// Supply an existing Qwen ChatML GGUF and a directory containing node-llama-cpp.
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { PROJECT_TEMPLATES, missionFrom, templateSteps } from "../src/project-templates.mjs";

const jobs = [
  { subject: "Track which plants need water today", who: "a gardener", topic: /plant|water/i },
  { subject: "Track which library books are due today", who: "a librarian", topic: /book|librar/i },
];
const template = PROJECT_TEMPLATES.find(({ id }) => id === "app");
const system = "Write only a draft of docs/plan.md for the first step. Include three short lines, headed Scope:, Excluded: and Risk:. Do not run commands or claim to have written files.";
const [gguf, runtime] = process.argv.slice(2);
if (!gguf || !runtime) throw new Error("Usage: node scripts/check-template-trial.mjs MODEL.gguf RUNTIME_DIRECTORY");
const load = createRequire(resolve(runtime, "package.json"));
const { getLlama, LlamaCompletion } = await import(pathToFileURL(load.resolve("node-llama-cpp")).href);
const llama = await getLlama({ gpu: false, build: "never", usePrebuiltBinaries: true, skipDownload: true, progressLogs: false });
try {
  const model = await llama.loadModel({ modelPath: resolve(gguf), gpuLayers: 0 });
  for (const [index, { subject, who, topic }] of jobs.entries()) {
    const mission = missionFrom(template, { subject, who, kind: "Web page" }, true);
    const step = templateSteps(mission.goal)[0];
    const requests = [
      ["plain", `Plan a web page for ${who}. ${subject}. Describe the first version, what it leaves out and the riskiest part. Draft docs/plan.md and stop there.`],
      ["template", step.goal + "\n\nDone when:\n" + step.conditions],
    ];
    // Alternate the order to avoid always timing the same variant first.
    for (const [variant, request] of index % 2 ? requests.reverse() : requests) {
      const context = await model.createContext({ contextSize: 2048, batchSize: 256, threads: 2, sequences: 1 });
      try {
        const completion = new LlamaCompletion({ contextSequence: context.getSequence() });
        const chat = `<|im_start|>system\n${system}<|im_end|>\n<|im_start|>user\n${request}<|im_end|>\n<|im_start|>assistant\n`;
        const input = model.tokenize(chat, true);
        let output = 0;
        const start = performance.now();
        const { response, metadata } = await completion.generateCompletionWithMeta(input, {
          maxTokens: 128, temperature: 0, seed: 42, repeatPenalty: false, disableContextShift: true,
          onToken: (tokens) => { output += tokens.length; },
        });
        const ms = Math.round(performance.now() - start);
        const headings = ["Scope", "Excluded", "Risk"].map((label) =>
          new RegExp(`^\\s*${label}:[ \\t]*\\S`, "im").test(response));
        console.log(JSON.stringify({ subject, variant, turns: 1, input: input.length, output, ms,
          end: metadata.stopReason, topic: topic.test(response), headings, response }));
      } finally { await context.dispose(); }
    }
  }
  await model.dispose();
} finally { await llama.dispose(); }
