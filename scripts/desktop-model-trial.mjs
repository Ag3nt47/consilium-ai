// Optional loopback service for the installed desktop trial. Uses only the two
// pinned GGUFs and a preinstalled CPU runtime. Nothing is fetched or executed
// from a model reply. Use a fresh profile with synthetic text only.
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const [runtime, embeddingFile, chatFile] = process.argv.slice(2);
if (!runtime || !chatFile || !embeddingFile) {
  throw new Error("Supply the runtime directory, the BGE GGUF and the Qwen GGUF.");
}
async function verify(file, digest) {
  const hash = createHash("sha256");
  for await (const part of createReadStream(file)) hash.update(part);
  if (hash.digest("hex") !== digest) throw new Error("Use the pinned GGUFs from the installed desktop trial.");
}
await verify(embeddingFile, "ec38e8da142596baa913124ae50550de284b6916bf59577ef2f0cb9660c2f514");
await verify(chatFile, "1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32");
const local = createRequire(resolve(runtime, "package.json"));
const { getLlama, LlamaCompletion } = await import(pathToFileURL(local.resolve("node-llama-cpp")).href);
const llama = await getLlama({ gpu: false, build: "never", usePrebuiltBinaries: true, skipDownload: true, progressLogs: false });
const bge = await llama.loadModel({ modelPath: resolve(embeddingFile), gpuLayers: 0 });
const embeddings = await bge.createEmbeddingContext({ contextSize: 512, threads: 2 });
const qwen = await llama.loadModel({ modelPath: resolve(chatFile), gpuLayers: 0 });
const embedName = "bge-small-en-v1.5";
const chatName = "qwen2.5-coder-0.5b-instruct";

async function embed(input) {
  if (!Array.isArray(input) || !input.length || input.length > 8) throw new Error("Invalid embedding batch.");
  const data = [];
  for (const text of input) {
    if (typeof text !== "string" || text.length > 4096) throw new Error("Invalid embedding text.");
    const { vector } = await embeddings.getEmbeddingFor(text);
    if (vector.length !== 384 || !vector.every(Number.isFinite) || !vector.some(x => x !== 0)) throw new Error("Invalid vector.");
    data.push({ index: data.length, embedding: Array.from(vector) });
  }
  console.log(JSON.stringify({ vectors: data.length, dimensions: 384 }));
  return { data };
}

async function chat(body, response) {
  const prompt = body.messages.map(({ role, content }) => {
    if (!["system", "user", "assistant"].includes(role) || typeof content !== "string") throw new Error("Expected text messages.");
    return `<|im_start|>${role}\n${content}<|im_end|>\n`;
  }).join("") + "<|im_start|>assistant\n";
  const tokens = qwen.tokenize(prompt, true);
  const limit = 128;
  if (tokens.length + limit >= 4096) throw new Error("Prompt too long.");
  console.log(JSON.stringify({ input: tokens.length, streaming: body.stream, hasPassage: prompt.includes("CEDAR-417") }));
  const context = await qwen.createContext({ contextSize: 4096, batchSize: 256, threads: 2, sequences: 1 });
  const signal = new AbortController();
  response.once("close", () => signal.abort());
  try {
    const completion = new LlamaCompletion({ contextSequence: context.getSequence() });
    const send = data => response.write(`data: ${JSON.stringify(data)}\n\n`);
    response.writeHead(200, { "Content-Type": "text/event-stream" });
    response.flushHeaders();
    let chunks = 0, output = 0;
    const { response: text, metadata } = await completion.generateCompletionWithMeta(tokens, {
      temperature: 0, seed: 42, maxTokens: limit, disableContextShift: true, signal: signal.signal,
      onToken: part => { output += part.length; },
      onTextChunk(content) {
        if (!content) return;
        chunks++;
        if (chunks === 1) console.log("First text chunk");
        if (chunks % 32 === 0) console.log(JSON.stringify({ streamingChunks: chunks }));
        send({ choices: [{ index: 0, delta: { content } }] });
      },
    });
    const usage = { prompt_tokens: tokens.length, completion_tokens: output, total_tokens: tokens.length + output };
    const finish = metadata.stopReason === "maxTokens" ? "length" : "stop";
    send({ choices: [{ index: 0, delta: {}, finish_reason: finish }], usage });
    response.end("data: [DONE]\n\n");
    console.log(JSON.stringify({ chunks, output, end: metadata.stopReason,
      answerSha256: createHash("sha256").update(text).digest("hex") }));
  } finally { await context.dispose(); }
}

// The app may immediately ask for another answer while the context of the
// previous one is being disposed. Serialize that request instead of issuing
// a quota error or running a second context at the same time.
let previous = Promise.resolve();
let pending = 0;
const server = createServer(async (request, response) => {
  const json = (status, value) => {
    response.writeHead(status, { "Content-Type": "application/json" });
    response.end(JSON.stringify(value));
  };
  if (request.headers.host !== `127.0.0.1:${server.address().port}` || request.headers.origin) return json(403, {});
  if (request.method === "GET" && request.url === "/v1/models") return json(200, { data: [{ id: chatName }] });
  if (request.method !== "POST" || !["/v1/embeddings", "/v1/chat/completions"].includes(request.url)) return json(404, {});
  if (pending >= 3) return json(503, {});
  pending++;
  const wait = previous;
  const { promise, resolve: release } = Promise.withResolvers();
  previous = promise;
  await wait;
  try {
    if (response.destroyed) return;
    const pieces = [];
    let size = 0;
    for await (const chunk of request) {
      if ((size += chunk.length) > 64 * 1024) throw new Error("Request too large.");
      pieces.push(chunk);
    }
    const body = JSON.parse(Buffer.concat(pieces).toString("utf8"));
    if (request.url === "/v1/embeddings" && body.model === embedName) return json(200, await embed(body.input));
    if (request.url === "/v1/chat/completions" && body.model === chatName && body.stream === true) return await chat(body, response);
    json(400, {});
  } catch (error) {
    console.error("Trial request failed", error.name);
    if (response.headersSent) response.destroy();
    else json(400, {});
  } finally { pending--; release(); }
});
server.listen(0, "127.0.0.1", () => console.log(`Listening at http://127.0.0.1:${server.address().port}`));
