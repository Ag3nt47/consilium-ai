// Optional CPU fixture for the ignored Rust trial. It only reads a local model and
// runtime, embeds the fixed synthetic messages below, and creates a new JSON file.
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const [modelPath, runtime, out] = process.argv.slice(2);
if (!modelPath || !runtime || !out) {
  throw new Error("Supply a GGUF path, directory with node-llama-cpp installed, and new output path.");
}
const known = new Map([
  ["263215c3cadd6e16740741a7624ab4cbb6c8e777688bd5331ecfbf5681c2f8ed", "all-MiniLM-L6-v2-Q8_0"],
  ["ec38e8da142596baa913124ae50550de284b6916bf59577ef2f0cb9660c2f514", "bge-small-en-v1.5-q8_0"],
]);
const hash = createHash("sha256");
for await (const chunk of createReadStream(modelPath)) hash.update(chunk);
const sha256 = hash.digest("hex");
const name = known.get(sha256);
if (!name) throw new Error("Choose one of the two pinned embedding models in docs/MENTOR_EMBEDDING_TRIAL.md.");

// Both models use plain text for indexed messages. Unlike search queries, both
// sides of the mentor comparison come from that same message index.
const texts = {
  password: "Send a password reset email to the user.",
  passwordAgain: "Email the user a link to reset their password.",
  passwordNear: "Send the user an email to reset their password.",
  passwordFailure: "The password reset link has expired.",
  failureAgain: "The link for resetting the password expired.",
  route: "Plan a hiking route through the mountains.",
  routeAgain: "Map out a trek in the hills.",
  routeFailure: "The trail crosses a closed bridge.",
  invoice: "Why does the invoice show the same charge twice?",
  invoiceAgain: "Why was I billed twice for one purchase?",
  invoiceFailure: "The receipt lists a duplicate item.",
  unrelated: "Change the color of the navigation bar.",
  opposite: "Do not send a password reset email to the user.",
};
const local = createRequire(resolve(runtime, "package.json"));
const { getLlama } = await import(pathToFileURL(local.resolve("node-llama-cpp")).href);
const llama = await getLlama({ gpu: false, build: "never", usePrebuiltBinaries: true, skipDownload: true, progressLogs: false });
const vectors = {};
try {
  const model = await llama.loadModel({ modelPath: resolve(modelPath), gpuLayers: 0 });
  try {
    const ctx = await model.createEmbeddingContext({ contextSize: 128, threads: 2 });
    try {
      for (const [id, text] of Object.entries(texts)) {
        const { vector } = await ctx.getEmbeddingFor(text);
        if (vector.length !== 384 || !vector.every(Number.isFinite) || !vector.some(x => x !== 0)) {
          throw new Error("Invalid embedding for " + id);
        }
        vectors[id] = Array.from(vector);
      }
    } finally { await ctx.dispose(); }
  } finally { await model.dispose(); }
} finally { await llama.dispose(); }
await writeFile(out, JSON.stringify({ name, sha256, texts, vectors }), { flag: "wx", mode: 0o600 });
console.log(name, Object.keys(vectors).length, "synthetic messages embedded on CPU");
