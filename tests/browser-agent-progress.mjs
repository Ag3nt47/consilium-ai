// Offline actual-Chrome layout proof. Serves only a static render of the actual component.
import assert from "node:assert/strict";
import { readFileSync, mkdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { resolve, join } from "node:path";
import vm from "node:vm";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import ts from "typescript-ast";
import * as progress from "../src/agent-progress.mjs";
const require = createRequire(import.meta.url), out = resolve(process.env.CONSILIUM_PROGRESS_ARTIFACTS || ".build-tmp/browser-progress");
mkdirSync(out, { recursive: true });
const component = readFileSync(new URL("../src/AgentProgress.tsx", import.meta.url), "utf8");
const exports = {};
vm.runInNewContext(ts.transpileModule(component, { compilerOptions: { module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.ReactJSX, target: ts.ScriptTarget.ES2022 } }).outputText, { exports, require: (name) => name === "./agent-progress.mjs" ? progress : name === "./api" ? { senderName: (id, agents) => agents.find((a) => a.id === id)?.name || id } : require(name) });
const doing = (id, completed, total, task) => ({ conversation: "chat", agent: id, kind: "running", label: "Running checks", detail: "hidden native log", started_at: 1, updated_at: 2, progress: { completed, total, current_task: task } });
function page(long = false) {
 const rows = renderToStaticMarkup(React.createElement(exports.AgentProgress, { conversation: "chat", turn: { conversation: "chat", state: "running", agents: ["gpt", "claude"] }, activities: { gpt: doing("gpt", 2, 5, long ? "A very long current task ".repeat(30) : "Verify the deployment"), claude: doing("claude", 1, 2, "Review the changes") }, agents: [{ id: "gpt", name: "GPT" }, { id: "claude", name: "Claude" }], peers: [] }));
 return `<!doctype html><html data-theme="glass"><meta charset="utf-8"><style>${readFileSync(new URL("../src/styles.css", import.meta.url), "utf8")}body{margin:0;padding:32px;display:block;min-height:100vh}.proof{width:100%}.thinking-slot{margin:0}</style><main class="proof"><div class="thinking-slot has-workers"><div class="thinking"><span class="pulse" aria-hidden="true"></span><div class="thinking-text"><div class="thinking-title">Explainability</div>Running verification</div></div>${rows}</div></main></html>`;
}
const server = createServer((req, res) => { res.setHeader("Content-Type", "text/html; charset=utf-8"); res.end(page(req.url === "/long")); });
await new Promise((done) => server.listen(9485, "127.0.0.1", done));
const chrome = spawn("C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", ["--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check", "--disable-background-networking", "--remote-debugging-port=9486", `--user-data-dir=${join(out, "chrome-profile")}`, "about:blank"], { stdio: "ignore" });
let ws, next = 1; const pending = new Map();
async function call(method, params = {}) { const id = next++; return new Promise((resolve, reject) => { pending.set(id, { resolve, reject }); ws.send(JSON.stringify({ id, method, params })); }); }
async function evaluate(expression) { const reply = await call("Runtime.evaluate", { expression, returnByValue: true }); if (reply.exceptionDetails) throw new Error(JSON.stringify(reply.exceptionDetails)); return reply.result.value; }
try {
 let tab; for (let i = 0; i < 80; i++) { try { tab = (await (await fetch("http://127.0.0.1:9486/json/list")).json()).find((t) => t.type === "page"); if (tab) break; } catch {} await new Promise((r) => setTimeout(r, 100)); }
 assert(tab, "isolated Chrome target available"); ws = new WebSocket(tab.webSocketDebuggerUrl); await new Promise((done, reject) => { ws.onopen = done; ws.onerror = reject; });
 ws.onmessage = (event) => { const msg = JSON.parse(event.data); if (!msg.id) return; const item = pending.get(msg.id); if (!item) return; pending.delete(msg.id); if (msg.error) item.reject(new Error(msg.error.message)); else item.resolve(msg.result); };
 await call("Page.enable"); await call("Emulation.setDeviceMetricsOverride", { width: 1240, height: 820, deviceScaleFactor: 1, mobile: false }); await call("Page.navigate", { url: "http://127.0.0.1:9485/" });
 for (let i = 0; i < 40; i++) { if (await evaluate("document.querySelectorAll('.agent-progress-item').length===2")) break; await new Promise((r) => setTimeout(r, 50)); }
 const desktop = await evaluate(`(() => {const rect=e=>{const r=e.getBoundingClientRect();return {x:r.x,y:r.y,right:r.right,bottom:r.bottom,width:r.width,height:r.height}};return {left:rect(document.querySelector('.thinking')),right:rect(document.querySelector('.agent-progress')),text:document.querySelector('.agent-progress').textContent,headers:document.querySelectorAll('.agent-progress header,.agent-progress progress,.agent-progress meter').length,rows:[...document.querySelectorAll('.agent-progress-item')].map(e=>({row:rect(e),name:rect(e.children[0]),task:rect(e.children[1]),percent:rect(e.children[2])}))}})()`);
 assert(desktop.right.x >= desktop.left.right + 8); assert.equal(desktop.text, "GPTVerify the deployment40%ClaudeReview the changes50%"); assert.equal(desktop.headers, 0);
 for (const row of desktop.rows) { assert(row.name.right <= row.task.x); assert(row.task.right <= row.percent.x); assert(row.percent.right <= desktop.right.right); }
 const png = await call("Page.captureScreenshot", { format: "png", captureBeyondViewport: false }); writeFileSync(join(out, "progress065-desktop.png"), Buffer.from(png.data, "base64"));
 await call("Emulation.setDeviceMetricsOverride", { width: 800, height: 820, deviceScaleFactor: 1, mobile: false }); await call("Page.navigate", { url: "http://127.0.0.1:9485/long" });
 for (let i = 0; i < 40; i++) { if (await evaluate("document.querySelector('.agent-progress-task')?.textContent.length>500")) break; await new Promise((r) => setTimeout(r, 50)); }
 const narrow = await evaluate(`(() => {const p=document.querySelector('.agent-progress'),r=p.getBoundingClientRect(),v=[...p.querySelectorAll('.agent-progress-value')].map(e=>e.getBoundingClientRect());return {width:innerWidth,pageWidth:document.documentElement.scrollWidth,panelRight:r.right,panelHeight:r.height,percentRight:v.map(x=>x.right),scrolls:p.querySelector('.agent-progress-list').scrollHeight>p.querySelector('.agent-progress-list').clientHeight}})()`);
 assert(narrow.pageWidth <= narrow.width); assert(narrow.panelRight <= narrow.width); assert(narrow.panelHeight <= 205); assert(narrow.scrolls); assert(narrow.percentRight.every((x) => x <= narrow.panelRight));
 const result = { passed: true, checks: 5, source: "actual AgentProgress.tsx + styles.css with synthetic plan data", desktop, narrow }; writeFileSync(join(out, "browser-progress065-results.json"), JSON.stringify(result, null, 2) + "\n"); console.log(JSON.stringify({ passed: true, checks: 5, out }));
} finally { if (ws) ws.close(); chrome.kill(); server.closeAllConnections(); await new Promise((done) => server.close(done)); }
