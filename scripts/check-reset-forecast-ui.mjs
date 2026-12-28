// Render the real App with deterministic demo data; no app connection or real profile is used.
// CONSILIUM_TEST_BROWSER=<Chromium executable> node scripts/check-reset-forecast-ui.mjs
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { basename, dirname, join, resolve } from "node:path";
import { runInNewContext } from "node:vm";
import { createServer } from "vite";

const folder = resolve(".build-tmp/reset-forecast-ui");
await mkdir(folder, { recursive: true });
const profile = await mkdtemp(join(folder, "profile-"));
const unitTest = await readFile("tests/reset-forecast.test.mjs", "utf8");
const signalLiteral = unitTest.match(/const signal = (\{[\s\S]*?\n\});/);
assert.ok(signalLiteral, "Use the exact regression signal from the unit test");
const signal = runInNewContext(`(${signalLiteral[1]})`);
const serializedSignal = JSON.stringify(signal);

const mockReleaseRuns = `<script>
const fetchPage = window.fetch.bind(window);
window.fetch = (url, options) => typeof url === "string" &&
  url.startsWith("https://api.github.com/repos/Ag3nt47/consilium-ai/actions/workflows/release.yml/runs?")
    ? Promise.resolve(Response.json({workflow_runs:[]}))
    : fetchPage(url, options);
</script>`;

await writeFile(join(folder, "index.html"), `<!doctype html><html><body><div id="root"></div>
${mockReleaseRuns}
<script type="module">
import React from "react";
import { createRoot } from "react-dom/client";
import { loadDemo } from "/src/demo-data";
import "/src/styles.css";
await loadDemo();
const { demoApi } = await import("/src/demo");
const scenario = new URLSearchParams(location.search).get("scenario") || "normal";
const official = scenario === "normal" ? ${JSON.stringify(serializedSignal)}
  : scenario === "long" ? "Reset window is expected after the next scheduled deployment. ".repeat(160)
  : '{"summary":';
window.fixture = { scenario, official, forecastCalls: 0 };
demoApi.resetForecast = async () => {
  window.fixture.forecastCalls++;
  return { chance_24h: 65, chance_48h: 88, confidence: "high", last_reset_at: null,
    official, fetched_at: 1796083200000 };
};
const { default: App } = await import("/src/App");
createRoot(document.getElementById("root")).render(React.createElement(App));
</script></body></html>`);

function connect(url) {
  return new Promise((resolveConnection, rejectConnection) => {
    const socket = new WebSocket(url);
    const pending = new Map();
    const handlers = new Map();
    let nextId = 0;
    socket.onmessage = ({ data }) => {
      const message = JSON.parse(data);
      if (message.method) {
        switch (message.method) {
          case "Runtime.exceptionThrown": handlers.get("Runtime.exceptionThrown")?.(message.params); break;
          case "Fetch.requestPaused": handlers.get("Fetch.requestPaused")?.(message.params); break;
        }
        return;
      }
      const request = pending.get(message.id);
      if (!request) return;
      pending.delete(message.id);
      clearTimeout(request.timer);
      if (message.error) request.reject(Error(message.error.message));
      else request.resolve(message.result);
    };
    socket.onerror = rejectConnection;
    socket.onopen = () => resolveConnection({
      on(method, callback) { handlers.set(method, callback); },
      call(method, params = {}) {
        return new Promise((resolveCall, rejectCall) => {
          const id = ++nextId;
          const timer = setTimeout(() => {
            pending.delete(id);
            rejectCall(Error("Browser timeout: " + method));
          }, 15_000);
          pending.set(id, { resolve: resolveCall, reject: rejectCall, timer });
          socket.send(JSON.stringify({ id, method, params }));
        });
      },
      close() {
        socket.close();
        for (const request of pending.values()) clearTimeout(request.timer);
      },
    });
  });
}

const server = await createServer({ server: { host: "127.0.0.1", port: 0, strictPort: false,
  watch: { ignored: ["**/.build-tmp/**"] } }, logLevel: "error" });
let chrome;
let browser;
let page;
const results = [];
const externalRequests = [];
const runtimeErrors = [];
const failures = [];
try {
  await server.listen();
  const origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  const executable = process.env.CONSILIUM_TEST_BROWSER || join(process.env.PROGRAMFILES || "C:/Program Files", "Google/Chrome/Application/chrome.exe");
  chrome = spawn(executable, ["--headless=new", "--disable-gpu", "--disable-extensions", "--disable-background-networking",
    "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--no-default-browser-check", "about:blank"],
  { windowsHide: true, stdio: ["ignore", "ignore", "pipe"] });
  const endpoint = await new Promise((resolveEndpoint, rejectEndpoint) => {
    let output = "";
    const timer = setTimeout(() => rejectEndpoint(Error("Browser startup timed out")), 15_000);
    chrome.once("error", error => { clearTimeout(timer); rejectEndpoint(error); });
    chrome.stderr.on("data", chunk => {
      output = (output + chunk).slice(-16_384);
      const found = output.match(/DevTools listening on (ws:\/\/[^\s]+)/);
      if (found) { clearTimeout(timer); resolveEndpoint(found[1]); }
    });
  });
  browser = await connect(endpoint);
  const { targetId } = await browser.call("Target.createTarget", { url: "about:blank" });
  const base = endpoint.replace(/^ws:/, "http:").replace(/\/devtools\/browser\/.*/, "");
  const targets = await (await fetch(base + "/json/list")).json();
  page = await connect(targets.find(target => target.id === targetId).webSocketDebuggerUrl);
  page.on("Runtime.exceptionThrown", event => runtimeErrors.push(event.exceptionDetails.exception?.description || event.exceptionDetails.text));
  page.on("Fetch.requestPaused", event => {
    const url = event.request.url;
    const local = url.startsWith(origin + "/") || url.startsWith("data:") || url.startsWith("blob:");
    if (!local) externalRequests.push(url);
    void page.call(local ? "Fetch.continueRequest" : "Fetch.failRequest", local
      ? { requestId: event.requestId }
      : { requestId: event.requestId, errorReason: "BlockedByClient" }).catch(() => {});
  });
  await page.call("Page.enable");
  await page.call("Runtime.enable");
  await page.call("Accessibility.enable");
  await page.call("Fetch.enable", { patterns: [{ urlPattern: "*", requestStage: "Request" }] });
  const evaluate = async expression => {
    const result = await page.call("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text);
    return result.result.value;
  };
  const until = async expression => {
    for (let step = 0; step < 200; step++) {
      if (await evaluate(`!!(${expression})`)) return;
      await new Promise(resolveDelay => setTimeout(resolveDelay, 40));
    }
    throw Error("Fixture condition failed: " + expression);
  };

  for (const scenario of ["normal", "long", "invalid"]) {
    for (const [width, height] of [[1240, 820], [1000, 700], [760, 520]]) {
      await page.call("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
      await page.call("Page.navigate", { url: `${origin}/.build-tmp/reset-forecast-ui/index.html?scenario=${scenario}` });
      await until("window.fixture?.forecastCalls > 0 && document.querySelector('.agent-gpt .usage-forecast-summary') && document.querySelector('.messages .msg')");
      await evaluate("document.fonts.ready");
      await new Promise(resolveDelay => setTimeout(resolveDelay, 200));
      const metrics = await evaluate(`(() => {
        const card = document.querySelector('.agent-gpt');
        const sidebar = document.querySelector('.sidebar');
        const summary = card.querySelector('.usage-forecast-summary');
        const source = card.querySelector('.usage-forecast .link');
        const box = element => { const r = element.getBoundingClientRect(); return { x:r.x, y:r.y, width:r.width, height:r.height, right:r.right, bottom:r.bottom }; };
        const style = getComputedStyle(summary);
        const ruler = summary.cloneNode();
        ruler.textContent = 'Reset';
        Object.assign(ruler.style, { display:'block', position:'absolute', visibility:'hidden', whiteSpace:'nowrap', width:'max-content', webkitLineClamp:'unset' });
        summary.parentElement.append(ruler);
        const lineHeight = ruler.getBoundingClientRect().height;
        ruler.remove();
        return { scenario:window.fixture.scenario, official:window.fixture.official, summary:summary.textContent, title:summary.title,
          cardText:card.textContent, card:box(card), sidebar:box(sidebar), summaryBox:box(summary), source:box(source),
          cardScrollWidth:card.scrollWidth, cardClientWidth:card.clientWidth, sidebarScrollWidth:sidebar.scrollWidth,
          sidebarClientWidth:sidebar.clientWidth, documentWidth:document.documentElement.scrollWidth, viewport:innerWidth,
          lineHeight, lineClamp:style.webkitLineClamp, summaryScrollHeight:summary.scrollHeight,
          visible:summary.checkVisibility(), sourceVisible:source.checkVisibility(), sourceDisabled:source.disabled,
          sourceName:source.textContent.trim(), fit:sidebar.dataset.fit, inApp:'__TAURI_INTERNALS__' in window,
          sidebarOverflowElements:[...sidebar.querySelectorAll('*')].filter(element => element.getBoundingClientRect().right > sidebar.getBoundingClientRect().right + 1).map(element => ({tag:element.tagName, class:element.className, text:element.textContent?.slice(0,100), box:box(element)})) };
      })()`);
      const label = `${scenario} ${width}x${height}`;
      await writeFile(join(folder, `${scenario}-${width}x${height}-metrics.json`), JSON.stringify(metrics, null, 2) + "\n");
      const screenshot = `${scenario}-${width}x${height}.png`;
      const captured = await page.call("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
      await writeFile(join(folder, screenshot), Buffer.from(captured.data, "base64"));
      let caseError;
      try {
        assert.equal(metrics.inApp, false, `${label}: the browser uses demo data`);
        assert.equal(metrics.documentWidth, width, `${label}: app has no horizontal overflow`);
        assert.ok(metrics.cardScrollWidth <= metrics.cardClientWidth + 1, `${label}: council card has no horizontal overflow`);
        assert.ok(metrics.card.right <= metrics.sidebar.right + 1, `${label}: card stays inside sidebar`);
        assert.ok(!metrics.cardText.includes('alert_event_id') && !metrics.cardText.includes('dated_commitment') && !metrics.cardText.includes('{'), `${label}: raw payload metadata is absent`);
        assert.equal(metrics.visible, true, `${label}: forecast remains expanded at every window height`);
        if (scenario === "normal") {
          assert.equal(metrics.official, serializedSignal, `${label}: exact serialized regression signal`);
          assert.equal(metrics.summary, `Reset announced: ${signal.summary}`);
          assert.equal(metrics.title, signal.summary);
        } else if (scenario === "invalid") {
          assert.equal(metrics.summary, "Global reset: 65% chance in 24 h (88% in 48 h)");
        } else {
          assert.ok(metrics.title.length <= 280, `${label}: long summary is bounded before render`);
          assert.equal(metrics.lineClamp, "3", `${label}: three-line CSS clamp is active`);
          if (metrics.visible) assert.ok(metrics.summaryScrollHeight > metrics.summaryBox.height + 1, `${label}: the long summary actually exercises clipping`);
        }
        if (metrics.visible) {
          assert.ok(metrics.summaryBox.height <= 3 * metrics.lineHeight + 1, `${label}: rendered summary stays within three lines`);
          assert.ok(metrics.summaryBox.right <= metrics.card.right + 1, `${label}: summary stays inside card`);
          assert.equal(metrics.sourceVisible, true, `${label}: source button remains visible`);
          assert.equal(metrics.sourceDisabled, false, `${label}: source button remains enabled`);
          assert.ok(metrics.source.bottom <= metrics.card.bottom + 1, `${label}: source button stays in card`);
          await evaluate(`(() => {
            const source = document.querySelector('.agent-gpt .usage-forecast .link');
            const tabbable = [...document.querySelectorAll('a[href],button,input,select,textarea,[tabindex]')]
              .filter(element => !element.disabled && element.tabIndex >= 0 && element.checkVisibility());
            const previous = tabbable[tabbable.indexOf(source) - 1];
            if (!previous) throw Error('Source button must be in the keyboard tab order');
            previous.focus();
          })()`);
          await page.call("Input.dispatchKeyEvent", { type: "keyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
          await page.call("Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
          assert.equal(await evaluate("document.activeElement === document.querySelector('.agent-gpt .usage-forecast .link')"), true, `${label}: the Tab key focuses the source button`);
          const tree = await page.call("Accessibility.getFullAXTree");
          assert.ok(tree.nodes.some(node => !node.ignored && node.role?.value === "button" && node.name?.value === "data: codex-reset.com"), `${label}: source button has an accessible name and role`);
          await evaluate("document.activeElement?.blur()");
        }
        assert.ok(metrics.sidebarScrollWidth <= metrics.sidebarClientWidth + 1, `${label}: sidebar has no horizontal overflow (${metrics.sidebarScrollWidth}/${metrics.sidebarClientWidth})`);
      } catch (error) {
        caseError = error.message;
        failures.push({ scenario, width, height, error: caseError });
      }
      delete metrics.official;
      delete metrics.cardText;
      results.push({ width, height, ...metrics, screenshot, ...(caseError ? { error: caseError } : {}) });
      console.log(`${label}: ${caseError ? "FAILED: " + caseError : "passed"}; sidebar fit ${metrics.fit}, forecast ${metrics.visible ? "visible" : "hidden by existing compact layout"}, rendered height ${metrics.summaryBox.height}px.`);
    }
  }
  await writeFile(join(folder, "results.json"), JSON.stringify({ passed: !failures.length && !runtimeErrors.length && !externalRequests.length, fixture: serializedSignal, results, failures, runtimeErrors, externalRequests }, null, 2) + "\n");
  assert.deepEqual(runtimeErrors, [], "No browser runtime exceptions");
  assert.deepEqual(externalRequests, [], "No external page requests; fixture stays local");
  assert.deepEqual(failures, [], "All rendered scenarios must pass");
  console.log("Reset forecast browser checks passed for all nine full-App scenarios. Evidence: " + folder);
} finally {
  page?.close();
  if (browser) { await browser.call("Browser.close").catch(() => {}); browser.close(); }
  if (chrome && chrome.exitCode === null) {
    await Promise.race([new Promise(resolveExit => chrome.once("exit", resolveExit)), new Promise(resolveDelay => setTimeout(resolveDelay, 3000))]);
    if (chrome.exitCode === null) chrome.kill();
  }
  await server.close();
  // Only remove the profile created inside this test's own artifact folder.
  assert.equal(dirname(profile), folder);
  assert.ok(basename(profile).startsWith("profile-"));
  await rm(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
}
