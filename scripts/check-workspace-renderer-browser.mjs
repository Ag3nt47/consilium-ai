import assert from "node:assert/strict";
import { pathToFileURL } from "node:url";
import { createServer } from "vite";

// Synthetic files and a stand-in for native guard readiness; no actual project or linked computer.
const playwright = process.env.CONSILIUM_PLAYWRIGHT_MODULE
  ? await import(pathToFileURL(process.env.CONSILIUM_PLAYWRIGHT_MODULE).href)
  : await import("playwright");
const browserKind = process.env.CONSILIUM_WORKSPACE_BROWSER || "webkit";
const fixture = `<!doctype html><div id="root" style="width:640px;height:420px"></div><script type="module">
import React from "react";
import {createRoot} from "react-dom/client";
import {api} from "/src/api.ts";
import WorkspaceModuleRenderer from "/src/WorkspaceModuleRenderer.tsx";
import WorkspaceModel from "/src/WorkspaceModel.tsx";
import "/src/styles.css";
const root = createRoot(document.getElementById("root"));
window.received = [];
window.guard = {supported: false, ready: false};
window.fetches = 0;
window.addEventListener("message", e => { if (e.data?.type === "fixture-received") window.received.push(e.data.bytes); });
api.projectWorkspaceModuleGuard = async () => window.guard;
api.projectWorkspaceModuleSource = async (name, document) => {
  const response = await fetch("/fixture-module/" + name, {method:"POST", body:document});
  if (!response.ok) throw new Error("Synthetic module staging failed");
  return response.text();
};
api.projectWorkspaceReleaseModule = async () => {};
api.modulesCatalog = async () => ({modules:[{name:"Fixture",renderers:[{id:"fixture",name:"Fixture",extensions:["step"],document:
  '<script>addEventListener("message",e=>{if(e.data?.type==="consilium-workspace-render")parent.postMessage({type:"fixture-received",bytes:[...new Uint8Array(e.data.bytes)]},"*")});<'+ '/script><html><head></head><body>Renderer fixture</body></html>'}]}]});
const preview = (path, revision) => ({path,name:path,workspace_root:"fixture",kind:"step",content:"",url:null,file_revision:revision,revision,size:3});
window.showModule = (revision) => root.render(React.createElement(WorkspaceModuleRenderer,{key:revision,preview:preview("model.step",revision),url:"/token/model.step"}));
window.showModel = (path) => root.render(React.createElement(WorkspaceModel,{key:path,preview:preview(path,path),url:location.origin+"/token/"+path,eco:true}));
window.clearPreview = () => root.render(null);
</script>`;

const triangle = new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]);
const gltf = (uri) => JSON.stringify({
  asset: { version: "2.0" }, scene: 0, scenes: [{ nodes: [0] }], nodes: [{ mesh: 0 }],
  meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }],
  buffers: [{ uri, byteLength: triangle.byteLength }],
  bufferViews: [{ buffer: 0, byteOffset: 0, byteLength: triangle.byteLength, target: 34962 }],
  accessors: [{ bufferView: 0, componentType: 5126, count: 3, type: "VEC3", min: [0,0,0], max: [1,1,0] }],
});
const requests = [];
const moduleDocuments = new Map();
let server;
let browser;
try {
  server = await createServer({
    configLoader: "native", logLevel: "error", optimizeDeps: { include: ["react", "react-dom/client"] },
    server: { host: "127.0.0.1", port: 0, strictPort: false, watch: null, ws: false },
    plugins: [{ name: "workspace-renderer-fixture", configureServer(vite) {
      vite.middlewares.use(async (req, res, next) => {
        const path = req.url?.split("?")[0];
        if (path === "/workspace-renderer-fixture.html") {
          res.setHeader("Content-Type", "text/html");
          // Keep the parent restrictive like the native app. This nonce permits Vite's own dev
          // bootstrap only; an iframe's inline script must use its separate document response.
          res.setHeader("Content-Security-Policy", "default-src 'self'; script-src 'self' 'nonce-workspace-fixture'; style-src 'self' 'unsafe-inline'; frame-src 'self'; connect-src 'self'; img-src 'self' data: blob:");
          res.end((await vite.transformIndexHtml(path, fixture)).replaceAll("<script", '<script nonce="workspace-fixture"'));
          return;
        }
        if (path?.startsWith("/fixture-module/") && req.method === "POST") {
          const chunks = [];
          for await (const chunk of req) chunks.push(chunk);
          const route = path.replace("/fixture-module/", "/__module_renderer/");
          moduleDocuments.set(route, Buffer.concat(chunks));
          return res.end(route);
        }
        if (path?.startsWith("/__module_renderer/")) {
          const document = moduleDocuments.get(path);
          moduleDocuments.delete(path);
          if (!document) { res.statusCode = 404; return res.end(); }
          res.setHeader("Content-Type", "text/html; charset=utf-8");
          res.setHeader("Content-Security-Policy", "sandbox allow-scripts; default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; font-src data:; media-src data: blob:; connect-src 'none'; object-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; form-action 'none'; base-uri 'none'; navigate-to 'none'");
          return res.end(document);
        }
        if (!path?.startsWith("/token/") && path !== "/outside.bin") return next();
        requests.push(path);
        if (path === "/token/model.step") return res.end(Buffer.from([1,2,3]));
        if (path === "/token/triangle.gltf") return res.end(gltf("triangle.bin"));
        if (path === "/token/outside.gltf") return res.end(gltf("../outside.bin"));
        if (path === "/token/triangle.bin") return res.end(Buffer.from(triangle.buffer));
        if (path === "/token/other.html") {
          res.setHeader("Content-Type", "text/html");
          return res.end('<script>addEventListener("message",e=>{if(e.data?.type==="consilium-workspace-render")parent.postMessage({type:"fixture-received",bytes:[99]},"*")});parent.postMessage({type:"consilium-workspace-renderer-ready",nonce:location.hash.slice(1)},"*")</script>Other document');
        }
        res.statusCode = 404;
        res.end();
      });
    }}],
  });
  await server.listen();
  const base = `http://127.0.0.1:${server.httpServer.address().port}`;
  const options = { headless: true };
  if (browserKind === "chromium") {
    if (process.env.CONSILIUM_CHROMIUM_EXECUTABLE) options.executablePath = process.env.CONSILIUM_CHROMIUM_EXECUTABLE;
    options.args = ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"];
  }
  browser = await playwright[browserKind].launch(options);
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", error => { errors.push(error.message); console.error(error.message); });
  await page.goto(base + "/workspace-renderer-fixture.html");
  await page.waitForFunction(() => typeof window.showModule === "function");

  await page.evaluate(() => window.showModule("unsupported"));
  await page.getByRole("alert").filter({hasText:"Native module navigation isolation is unavailable"}).waitFor();
  assert.equal(requests.filter(path => path === "/token/model.step").length, 0);

  await page.evaluate(() => { window.guard = {supported:true,ready:false}; window.showModule("guarded"); });
  const frame = page.locator("iframe[name^='consilium-workspace-module-renderer-']");
  await frame.waitFor();
  assert.equal(await frame.getAttribute("src"), "about:blank");
  assert.equal(moduleDocuments.size, 0);
  await page.evaluate(() => window.postMessage({type:"consilium-workspace-renderer-ready",nonce:"forged"},"*"));
  assert.equal(requests.filter(path => path === "/token/model.step").length, 0);
  await page.evaluate(() => { window.guard.ready = true; });
  await page.waitForFunction(() => window.received.length === 1);
  assert.deepEqual(await page.evaluate(() => window.received), [[1,2,3]]);
  assert.equal(requests.filter(path => path === "/token/model.step").length, 1);

  // A browser-only fixture can navigate; the native WebView2 guard itself is tested in Rust.
  // Even then, a subsequent load/forged ready message cannot receive another copy of file bytes.
  await frame.evaluate((element) => {
    const nonce = element.name.split("-").at(-1);
    element.src = "/token/other.html#" + nonce;
  });
  await page.frameLocator("iframe").getByText("Other document").waitFor();
  await page.evaluate(() => window.clearPreview());
  assert.deepEqual(await page.evaluate(() => window.received), [[1,2,3]]);
  assert.equal(requests.filter(path => path === "/token/model.step").length, 1);

  // Headless WebKit may have platform-specific WebGL availability. Always test the delivery
  // boundary above; test actual geometry/loading and error overlays on Chromium with software GL.
  if (browserKind === "chromium") {
    await page.evaluate(() => window.showModel("triangle.gltf"));
    await page.locator(".workspace-model-canvas canvas").waitFor();
    await page.waitForFunction(() => performance.getEntriesByType("resource").some(entry => entry.name.endsWith("/triangle.bin")));
    assert.equal(await page.locator(".workspace-model-help").count(), 1);
    await page.evaluate(() => window.showModel("outside.gltf"));
    await page.getByRole("alert").filter({hasText:"outside this project workspace"}).waitFor();
    assert.ok(!requests.includes("/outside.bin"));
    assert.equal(await page.locator(".workspace-model-canvas canvas").count(), 0);
  }
  assert.deepEqual(errors, []);
  console.log(`${browserKind}: native readiness/opaque handshake, one-shot module delivery, subsequent navigation, ${browserKind === "chromium" ? "glTF geometry and rejected external asset" : "unsupported native guard"} passed.`);
} finally {
  await browser?.close();
  await server?.close();
}
