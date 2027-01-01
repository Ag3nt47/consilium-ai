// Full-App demo checks: no real app connection, profile or command execution.
// node scripts/check-council-controls-ui.mjs [path/to/repository]
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const repo = resolve(process.argv[2] || process.cwd());
const review = resolve(process.env.CONSILIUM_REVIEW_OUTPUT || join(repo, ".build-tmp/council-controls-ui"));
await mkdir(review,{recursive:true});
const output = await mkdtemp(join(review, "browser-evidence-"));
const profile = await mkdtemp(join(output, "profile-"));
const { createServer } = await import(pathToFileURL(join(repo, "node_modules/vite/dist/node/index.js")));
// No source is configured in demo mode. Any release request is a privacy regression.
const mockReleaseRuns = "";

const fixturePath = "/__council050_review__.html";
const fixture = `<!doctype html><html><head><meta charset="utf-8"></head><body><div id="root"></div>
${mockReleaseRuns}
<script type="module">
import React from "react";
import { createRoot } from "react-dom/client";
import { loadDemo } from "/src/demo-data";
import "/src/styles.css";
await loadDemo();
const { demoApi } = await import("/src/demo");
const count = Number(new URLSearchParams(location.search).get("members") || 6);
const autoContinue = new URLSearchParams(location.search).get("auto_continue") !== "off";
const alwaysRun = new URLSearchParams(location.search).has("always_run");
const ids = ["gpt", "claude", "gemini", "grok", "deepseek", "llama"].slice(0, count);
const names = ["ChatGPT", "Claude", "Gemini", "Grok", "DeepSeek", "Llama"];
const windows = [{label:"5-hour limit",remaining_percent:74,resets_at:Date.now()+3600000},{label:"Weekly limit",remaining_percent:88,resets_at:Date.now()+86400000}];
const sample = (await demoApi.agents())[0];
const agents = ids.map((id, index) => ({...sample, id, name:names[index], company:"Review fixture", member:true,
  transport:"local-cli", tool:"Fixture CLI", hint:"", available:true, signed_in:true,
  usage:index === count - 1 ? null : index === 0 ? {
    remaining_percent:61, windows, overall:{windows:[...windows,{label:"Monthly",remaining_percent:83}]},
    model:{label:"Test model",remaining_percent:61,shared:false,windows:[{label:"Model allowance",remaining_percent:61}]}
  } : {remaining_percent:74, windows}
}));
window.fixture = {count, ids, settings:[], commands:[], on:false, fullCapacityWorkspace:null, failEnable:false, forecastCalls:0};
const noProject = new URLSearchParams(location.search).has("no_project");
if (new URLSearchParams(location.search).has("mirror")) {
  const list = demoApi.list;
  demoApi.list = async () => (await list()).map(chat => ({...chat, mirrored_at: 1}));
}
if (noProject) {
  const list = demoApi.list;
  const projects = new Map();
  window.fixture.picks = 0;
  demoApi.list = async () => (await list()).map(chat => ({...chat, workspace:projects.get(chat.id) ?? null}));
  demoApi.pickFolder = async () => ++window.fixture.picks === 1 ? null : "/projects/local-game";
  demoApi.setWorkspace = async (id, folder) => {
    projects.set(id, folder);
    return (await demoApi.list()).find(chat => chat.id === id);
  };
}
if (new URLSearchParams(location.search).has("linked")) {
  window.fixture.switches = [];
  demoApi.linkedAiSwitches = async () => ids.map((agent, index) => ({
    node:"demo-node-win", agent, on:true, applied:index === 1 ? null : true, needs_new_request:false,
  }));
  demoApi.setLinkedAiOn = async (_chat, node, agent, on) => window.fixture.switches.push({node, agent, on});
}
demoApi.agents = async () => agents;
demoApi.listModels = async (id) => id === "gpt"
  ? [{id:"gpt-6.3-astra",name:"GPT-6.3 Astra"},{id:"gpt-6.2-sol",name:"GPT-6.2 Sol"}]
  : id === "claude" ? [{id:"fable",name:"Fable"},{id:"opus",name:"Opus"},{id:"sonnet",name:"Sonnet"},{id:"haiku",name:"Haiku"}] : [];
demoApi.setModel = async (id, model) => { agents.find(agent => agent.id === id).model = model; };
demoApi.usage = async () => Object.fromEntries(agents.map(agent => [agent.id, agent.usage]));
demoApi.getCouncil = async () => ({members:ids,access:{},default_workspace:noProject ? null : "/projects",default_access:"edit",auto_run_commands:alwaysRun,auto_continue:autoContinue});
demoApi.load = async (conversation) => alwaysRun ? [{
  id:"fixture-approval",seq:1,ts:Date.now(),conversation,sender:"gpt",kind:"message",to:[],
  text:"REQUEST: Review the fixture?",requests:["Review the fixture?"],add_ai:[],
}] : [];
demoApi.running = async () => [];
demoApi.runningCommands = async () => [];
demoApi.chatAutoRun = async () => ({on:window.fixture.on, full_capacity:!!window.fixture.fullCapacityWorkspace});
demoApi.setChatAutoRun = async (conversation,on,fullCapacityWorkspace) => {
  window.fixture.settings.push({conversation,on,fullCapacityWorkspace});
  if (on && window.fixture.failEnable) throw Error("fixture enable rejected");
  window.fixture.on = on;
  window.fixture.fullCapacityWorkspace = on ? fullCapacityWorkspace ?? null : null;
  return demoApi.chatAutoRun();
};
demoApi.runCommand = async (...args) => {window.fixture.commands.push(args); return "fixture-only";};
demoApi.resetForecast = async () => {
  window.fixture.forecastCalls++;
  return {chance_24h:65,chance_48h:88,confidence:"high",last_reset_at:null,
    official:"Reset announced during fixture verification",fetched_at:Date.now()};
};
demoApi.claudeResetHistory = async () => ({last_reset_at:Date.now()-86400000,mean_gap_days:7,reset_count:3});
const { default: App } = await import("/src/App");
createRoot(document.getElementById("root")).render(React.createElement(App));
</script></body></html>`;
await writeFile(join(output, "fixture.html"), fixture);

const voiceFixturePath = "/__council_voice_review__.html";
const localPowerFixturePath = "/__council_low_memory_review__.html";
const localPowerFixture = `<!doctype html><html><head><meta charset="utf-8"></head><body><div id="root"></div>
${mockReleaseRuns}
<script type="module">
import React from "react";
import { createRoot } from "react-dom/client";
import { loadDemo } from "/src/demo-data";
import "/src/styles.css";
await loadDemo();
const { demoApi } = await import("/src/demo");
localStorage.setItem("consilium.prefs", JSON.stringify({autoUpdate:false, bingWallpaper:false}));
window.lowMemoryChecks = [];
window.lowMemoryRace = null;
window.confirm = () => true;
const existingAgents = await demoApi.agents();
const localModel = {
  id:"fixture-model", name:"Fixture model", company:"Local", tool:"Ollama",
  member:false, access:"chat", transport:"api", local_model:true, local_power:"off",
  available:true, signed_in:true, version:null, path:null, usage:null, hint:"",
};
demoApi.agents = async () => {
  const snapshot = {...localModel};
  const race = window.lowMemoryRace;
  if (race && snapshot.local_power === "starting" && !race.releaseStale) {
    await new Promise(resolve => { race.releaseStale = resolve; });
  } else if (race?.releaseStale && !race.releaseFresh) {
    race.freshState = snapshot.local_power;
    await new Promise(resolve => { race.releaseFresh = resolve; });
  }
  return [...existingAgents, snapshot];
};
demoApi.localPowerOn = async (id, force) => {
  window.lowMemoryChecks.push({id, force});
  const race = window.lowMemoryRace;
  if (!force && race && !race.releasePower) {
    localModel.local_power = "starting";
    await new Promise(resolve => { race.releasePower = resolve; });
  }
  localModel.local_power = force ? "on" : "off";
  return force
    ? {state:"on"}
    : {state:"off", short_by_mb:1536, detail:"The model needs 6.6 GB and 5.1 GB is free.", freed:[], top_apps:[]};
};
const { default: App } = await import("/src/App");
createRoot(document.getElementById("root")).render(React.createElement(App));
</script></body></html>`;
const voiceFixture = `<!doctype html><html><head><meta charset="utf-8"></head><body><div id="root"></div>
${mockReleaseRuns}
<script type="module">
import React from "react";
import { createRoot } from "react-dom/client";
import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import "/src/styles.css";

localStorage.setItem("consilium.prefs", JSON.stringify({autoUpdate:false, bingWallpaper:false}));
const state = window.voiceFixture = {toggles:[], submissions:[], reads:[], finishes:[], checks:[], powerCalls:[], captures:0, releases:0};
const events = [];
mockWindows("main");
const { demoApi } = await import("/src/demo");
mockIPC(async (command, args) => {
  if (command.startsWith("local_power_")) state.powerCalls.push(command);
  switch (command) {
    case "agents_status": {
      const members = await demoApi.agents();
      if (location.search !== "?health") return members;
      const local = {...members[0], name:"Fixture model", id:"diagnostic", local_model:true, local_power:"off", usage:null};
      return [members[0], local, {...local, name:"Paired model", id:"paired", local_power:null}];
    }
    case "local_model_check":
      state.checks.push(args);
      return new Promise((resolve, reject) => {
        state.finishCheck = resolve;
        state.rejectCheck = reject;
      });
    case "agents_usage": return demoApi.usage();
    case "get_council": return demoApi.getCouncil();
    case "get_conversation_sync_status": return {};
    case "list_conversations": return demoApi.list();
    case "load_conversation": return events.filter(event => event.conversation === args.id);
    case "missions": return demoApi.missions(args.id);
    case "chat_stop_state": return demoApi.stopState(args.id);
    case "tasks_get": return {tasks:[], next:1};
    case "archived_models":
    case "running_commands":
    case "project_versions":
    case "ci_status":
    case "switched_off":
    case "inbox_replay_result": return [];
    case "update_download_status": return demoApi.updateDownloadStatus();
    case "transcription_status": return {installed:true, downloading:false};
    case "set_voice": {
      state.toggles.push({id:args.id, on:args.on});
      const seq = events.length + 1;
      const event = {
        id:"voice-" + seq, seq, ts:Date.now(), conversation:args.id, sender:"consilium",
        kind:"system", text:args.on ? "Voice chat is on." : "Voice chat is off.",
        to:[], requests:[], add_ai:[],
      };
      events.push(event);
      await emit("consilium://event", event);
      return event;
    }
    case "attach_clipboard_image":
      if (!args.defer) throw new Error("The draft must check the result before saving");
      return new Promise((resolve, reject) => state.reads.push({resolve, reject, id:args.id}));
    case "finish_clipboard_image":
      state.finishes.push(args);
      if (!args.save) return null;
      return {kind:"image",size:64,name:args.ticket + ".png",path:args.ticket + ".png"};
    case "send_message":
      state.submissions.push(args.text);
      state.files = args.attachments?.map(file => file.name);
      throw new Error("The fixture does not send messages");
    default: return null;
  }
}, {shouldMockEvents:true});

navigator.mediaDevices.getUserMedia = async () => {
  state.captures++;
  const source = new AudioContext();
  const stream = source.createMediaStreamDestination().stream;
  const track = stream.getAudioTracks()[0];
  const stop = track.stop.bind(track);
  track.stop = () => {
    state.releases++;
    stop();
    void source.close();
  };
  return stream;
};
const { default: App } = await import("/src/App");
createRoot(document.getElementById("root")).render(React.createElement(App));
</script></body></html>`;

function connect(url) {
  return new Promise((resolveConnection, rejectConnection) => {
    const socket = new WebSocket(url);
    const pending = new Map();
    const handlers = new Map();
    let nextId = 0;
    socket.onmessage = ({data}) => {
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
          const timer = setTimeout(() => { pending.delete(id); rejectCall(Error("Browser timeout: " + method)); }, 15000);
          pending.set(id, {resolve:resolveCall,reject:rejectCall,timer});
          socket.send(JSON.stringify({id,method,params}));
        });
      },
      close() { socket.close(); for (const request of pending.values()) clearTimeout(request.timer); },
    });
  });
}

const server = await createServer({
  root:repo,
  configFile:join(repo,"vite.config.ts"),
  configLoader:"native",
  // Avoid writing Vite's dependency cache into the reviewed worktree.
  cacheDir:join(output,"vite-cache"),
  optimizeDeps:{include:["react","react-dom/client"]},
  server:{host:"127.0.0.1",port:0,strictPort:false,watch:{ignored:["**/.build-tmp/**"]}},
  logLevel:"error",
  plugins:[{
    name:"council050-local-fixture",
    configureServer(vite) {
      vite.middlewares.use(async (req,res,next) => {
        const path = req.url?.split("?")[0];
        const html = path === fixturePath ? fixture : path === voiceFixturePath ? voiceFixture : path === localPowerFixturePath ? localPowerFixture : null;
        if (html === null) return next();
        try {
          // Reuse Vite's real HTML transforms (including its React development preamble).
          res.statusCode=200;
          res.setHeader("Content-Type","text/html");
          res.end(await vite.transformIndexHtml(req.url,html));
        } catch(error) {next(error);}
      });
    },
  }],
});

let chrome;
let browser;
let page;
let origin;
const results=[];
const runtimeErrors=[];
const externalRequests=[];
const failures=[];
const delay=ms=>new Promise(resolveDelay=>setTimeout(resolveDelay,ms));
async function evaluate(expression) {
  const result=await page.call("Runtime.evaluate",{expression,returnByValue:true,awaitPromise:true});
  if(result.exceptionDetails) throw Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text);
  return result.result.value;
}
async function until(expression, attempts=250) {
  for(let step=0;step<attempts;step++) {
    if(await evaluate(`!!(${expression})`)) return;
    await delay(40);
  }
  throw Error("Fixture condition failed: "+expression);
}
async function capture(name) {
  const shot=await page.call("Page.captureScreenshot",{format:"png",captureBeyondViewport:false});
  await writeFile(join(output,name+".png"),Buffer.from(shot.data,"base64"));
}
async function check(name,body) {
  try {const metrics=await body();results.push({name,passed:true,metrics});console.log("PASS "+name);}
  catch(error) {failures.push({name,error:error.stack||String(error)});results.push({name,passed:false,error:error.message});console.log("FAIL "+name+": "+error.message);}
}
// Escape characters CodeQL treats as unsafe when a value is embedded in evaluated source.
const literal = value => JSON.stringify(value).replace(/[<>\b\f\n\r\t\0\u2028\u2029]/g, c => "\\u" + c.charCodeAt(0).toString(16).padStart(4, "0"));
async function click(selector) {
  await evaluate(`(() => {const element=document.querySelector(${literal(selector)});if(!element || !element.checkVisibility() || element.disabled) throw Error("Unclickable "+${literal(selector)});element.click();})()`);
}
async function center(selector) {
  return evaluate("(() => { const rect = document.querySelector(" + literal(selector) + ").getBoundingClientRect();" +
    "return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 }; })()");
}
async function move(point) {
  await page.call("Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
}
async function mouseClick(point) {
  await page.call("Input.dispatchMouseEvent", { type: "mousePressed", button: "left", clickCount: 1, ...point });
  await page.call("Input.dispatchMouseEvent", { type: "mouseReleased", button: "left", clickCount: 1, ...point });
}
async function key(key, windowsVirtualKeyCode, text) {
  const event = { key, code: key === " " ? "Space" : key, windowsVirtualKeyCode };
  await page.call("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", ...event, text });
  await page.call("Input.dispatchKeyEvent", { type: "keyUp", ...event });
}
async function navigate(width,height,count,autoContinue=true,linked=false,noProject=false,mirror=false,alwaysRun=false) {
  await page.call("Emulation.setDeviceMetricsOverride",{width,height,deviceScaleFactor:1,mobile:false});
  await page.call("Page.navigate",{url:`${origin}${fixturePath}?theme=netrunner&members=${count}&step=5&auto_continue=${autoContinue?"on":"off"}${linked?"&linked":""}${noProject?"&no_project":""}${mirror?"&mirror":""}${alwaysRun?"&always_run":""}`});
  await until(`window.fixture?.forecastCalls > 0 && document.querySelectorAll('.agent-list .agent').length === ${count} && document.querySelector('.autorun-off') && document.querySelectorAll('.agent-gpt .usage-row').length === 4`);
  await evaluate("document.fonts.ready");
  await delay(180);
  assert.equal(await evaluate("'__TAURI_INTERNALS__' in window"),false,"fixture must never connect to Tauri");
}

try {
  await server.listen();
  origin=`http://127.0.0.1:${server.httpServer.address().port}`;
  const executable=process.env.CONSILIUM_TEST_BROWSER || join(process.env.PROGRAMFILES||"C:/Program Files","Google/Chrome/Application/chrome.exe");
  chrome=spawn(executable,["--headless=new","--disable-gpu","--disable-extensions","--disable-background-networking",
    "--remote-debugging-port=0",`--user-data-dir=${profile}`,"--no-first-run","--no-default-browser-check","about:blank"],
    {windowsHide:true,stdio:["ignore","ignore","pipe"]});
  const endpoint=await new Promise((resolveEndpoint,rejectEndpoint)=>{
    let output="";
    const timer=setTimeout(()=>rejectEndpoint(Error("Browser startup timed out")),15000);
    chrome.once("error",error=>{clearTimeout(timer);rejectEndpoint(error);});
    chrome.stderr.on("data",chunk=>{
      output=(output+chunk).slice(-16384);
      const found=output.match(/DevTools listening on (ws:\/\/[^\s]+)/);
      if(found){clearTimeout(timer);resolveEndpoint(found[1]);}
    });
  });
  browser=await connect(endpoint);
  const {targetId}=await browser.call("Target.createTarget",{url:"about:blank"});
  const base=endpoint.replace(/^ws:/,"http:").replace(/\/devtools\/browser\/.*/,"");
  const targets=await (await fetch(base+"/json/list")).json();
  page=await connect(targets.find(target=>target.id===targetId).webSocketDebuggerUrl);
  page.on("Runtime.exceptionThrown",event=>runtimeErrors.push(event.exceptionDetails.exception?.description||event.exceptionDetails.text));
  page.on("Fetch.requestPaused",event=>{
    const url=event.request.url;
    const local=url.startsWith(origin+"/")||url.startsWith("data:")||url.startsWith("blob:");
    if(!local) externalRequests.push(url);
    void page.call(local?"Fetch.continueRequest":"Fetch.failRequest",local?{requestId:event.requestId}:{requestId:event.requestId,errorReason:"BlockedByClient"}).catch(()=>{});
  });
  await page.call("Page.enable");
  await page.call("Runtime.enable");
  await page.call("Fetch.enable",{patterns:[{urlPattern:"*",requestStage:"Request"}]});

  await check("low-memory approval stays inside Add AI and restores power-button focus", async () => {
    await page.call("Page.navigate", {url:origin + localPowerFixturePath});
    const add = '[aria-label="Add an AI, device or harness"]';
    // The same model may also be present in a collapsed council section.
    const button = '[aria-labelledby="add-ai-title"] [aria-label="Turn On Fixture model"]';
    const poweredOn = '[aria-labelledby="add-ai-title"] [aria-label="Turn Off Fixture model"]';
    const warning = "[role=alertdialog]";
    // On a cold Vite cache the first demo imports can outlast the interaction timeout.
    await until(`document.querySelector(${literal(add)})`, 1500);
    await click(add);
    await until("document.querySelector('.add-choice')");
    await click(".add-choice");
    await until(`document.querySelector(${literal(button)})`);
    await evaluate(`document.querySelector(${literal(button)}).focus()`);
    const openWarning = async () => {
      await click(button);
      await until(`document.querySelector(${literal(warning)})`);
      assert.equal(await evaluate("document.activeElement.textContent.trim()"), "Cancel");
    };
    const openRacingWarning = async () => {
      // The real native preflight posts a "turning on" note and triggers a status
      // refresh. Capture its in-flight starting snapshot before the preflight ends.
      const checkSetup = '[title="Check install and sign-in status"]';
      await until(`document.querySelector(${literal(checkSetup + ":not(:disabled)")})`);
      await evaluate("window.lowMemoryRace = {}");
      await click(button);
      await until("typeof window.lowMemoryRace.releasePower === 'function'");
      await click(checkSetup);
      await until("typeof window.lowMemoryRace.releaseStale === 'function'");
      await evaluate("window.lowMemoryRace.releasePower()");
      await until(`document.querySelector(${literal(warning)})`);
      assert.equal(await evaluate("document.activeElement.textContent.trim()"), "Cancel");
      await evaluate("window.lowMemoryRace.releaseStale()");
      await until(`typeof window.lowMemoryRace.releaseFresh === 'function' &&
        JSON.parse(localStorage.getItem('consilium.agents.v1')).find(agent =>
          agent.id === 'fixture-model')?.local_power === 'starting'`);
      assert.equal(await evaluate("window.lowMemoryRace.freshState"), "off");
    };
    const waitForDismissal = () => until(`!document.querySelector(${literal(warning)})
      && document.querySelector('#add-ai-title')
      && document.activeElement.matches(${literal(button)})`);

    await openRacingWarning();
    assert.deepEqual(await evaluate("window.lowMemoryChecks"), [{id:"fixture-model",force:false}]);
    await key("Tab", 9);
    assert.equal(await evaluate("document.activeElement.textContent.trim()"), "Start anyway");
    await key("Tab", 9);
    assert.equal(await evaluate("document.activeElement.textContent.trim()"), "Cancel");
    await key("Escape", 27);
    await waitForDismissal();
    assert.equal(await evaluate(`document.querySelector(${literal(button)}).disabled`), false);
    await evaluate("window.lowMemoryRace.releaseFresh()");
    await until("JSON.parse(localStorage.getItem('consilium.agents.v1')).find(agent => agent.id === 'fixture-model')?.local_power === 'off'");
    await waitForDismissal();
    await evaluate("window.lowMemoryRace = null");
    assert.equal(await evaluate("window.lowMemoryChecks.length"), 1);

    await openWarning();
    await click(`${warning} .confirm-actions .btn:not(.primary)`);
    await waitForDismissal();
    assert.equal(await evaluate("window.lowMemoryChecks.length"), 2);

    await openWarning();
    await evaluate(`document.querySelector(${literal(warning)}).parentElement.click()`);
    await waitForDismissal();
    assert.equal(await evaluate("window.lowMemoryChecks.length"), 3);

    await openRacingWarning();
    await click(`${warning} .primary`);
    await until("window.lowMemoryChecks.length === 5");
    await until(`!document.querySelector(${literal(warning)})
      && document.querySelector('#add-ai-title')
      && document.activeElement.matches(${literal(poweredOn)})`);
    await evaluate("window.lowMemoryRace.releaseFresh()");
    await until("JSON.parse(localStorage.getItem('consilium.agents.v1')).find(agent => agent.id === 'fixture-model')?.local_power === 'on'");
    await until(`!document.querySelector(${literal(warning)})
      && document.querySelector('#add-ai-title')
      && document.activeElement.matches(${literal(poweredOn)})`);
    await evaluate("window.lowMemoryRace = null");
    assert.deepEqual(await evaluate("window.lowMemoryChecks.map(call=>call.force)"), [false,false,false,false,true]);

    await key("Escape", 27);
    await until(`!document.querySelector('#add-ai-title') && document.activeElement.matches(${literal(add)})`);
  });

  await check("voice-mic-switches-modes-without-sending-the-draft",async()=>{
    await page.call("Page.navigate",{url:origin+voiceFixturePath});
    await until("document.querySelector('.composer-row .voice-toggle:not(:disabled)')", 1500);
    const initial=await evaluate(`(() => {
      const mic=document.querySelector('.voice-toggle');
      return {
        visible:mic.checkVisibility(),
        label:mic.getAttribute('aria-label'),
        type:mic.type,
        besideAttach:mic.previousElementSibling.getAttribute('aria-label')==='Attach files',
        advancedControls:!!document.querySelector('.composer-controls .rounds, .composer-controls label[title^="Let the AIs respond"]'),
        pressed:mic.getAttribute('aria-pressed'),
      };
    })()`);
    assert.deepEqual(initial,{visible:true,label:"Voice chat",type:"button",besideAttach:true,advancedControls:false,pressed:"false"});
    const draft = "Keep this unsent typed draft";
    await evaluate("document.querySelector('.composer-row textarea').focus()");
    await page.call("Input.insertText",{text:draft});
    await evaluate("document.querySelector('.voice-toggle').focus()");
    for(const type of ["keyDown","keyUp"]) {
      await page.call("Input.dispatchKeyEvent",{type,key:" ",code:"Space",windowsVirtualKeyCode:32});
    }
    await until("document.querySelector('.voice-toggle[aria-pressed=true]') && window.voiceFixture.captures===1");
    assert.equal(await evaluate("document.querySelector('.composer-row textarea').value"),draft);
    assert.deepEqual(await evaluate("window.voiceFixture.submissions"),[]);
    await capture("composer-voice-active");
    await click(".voice-toggle");
    await until("document.querySelector('.voice-toggle[aria-pressed=false]') && window.voiceFixture.releases===1");
    const final=await evaluate(`({
      draft:document.querySelector('.composer-row textarea').value,
      toggles:window.voiceFixture.toggles,
      captures:window.voiceFixture.captures,
      releases:window.voiceFixture.releases,
      submissions:window.voiceFixture.submissions,
    })`);
    assert.equal(final.draft,draft);
    assert.deepEqual(final.toggles.map(toggle=>toggle.on),[true,false]);
    assert.ok(final.toggles[0].id);
    assert.equal(final.toggles[0].id,final.toggles[1].id);
    assert.equal(final.captures,1);
    assert.equal(final.releases,1);
    assert.deepEqual(final.submissions,[]);
    await capture("composer-voice-inactive");
    return {initial,final};
  });

  await check("clipboard capture stays with the draft that requested it", async () => {
    await page.call("Page.navigate", {url:origin + voiceFixturePath + "?clipboard"});
    const attach = '[aria-label="Attach clipboard image"]';
    const draft = "Look at this screenshot";
    const input = "document.querySelector('.composer-row textarea')";
    await until(`location.search === '?clipboard' && document.querySelector('${attach}:not(:disabled)')`, 1500);
    await evaluate(input + ".focus()");
    await page.call("Input.insertText", {text:draft});
    await until("document.querySelector('.composer-row .primary:not(:disabled)')");
    await click(attach);
    await until("window.voiceFixture.reads.length === 1");
    await evaluate(input + ".focus()");
    await key("Enter", 13);
    assert.deepEqual(await evaluate("window.voiceFixture.submissions"), [], "Enter must not send the draft before the image arrives");
    assert.equal(await evaluate(input + ".value"), draft);
    assert.ok(await evaluate("document.querySelector('.composer-row .primary').disabled"));
    assert.ok(await evaluate(`document.querySelector('${attach}').disabled`));

    // Return to the same ID and start a second read before the first completes.
    for (const index of [2, 1]) {
      await click(".chat-select-btn");
      const row = ".chat-select-list .conv:nth-child(" + index + ")";
      await until(`document.querySelector('${row}:not(.active)')`);
      const title = await evaluate(`document.querySelector('${row} .conv-title').textContent`);
      await click(row);
      await until(`document.querySelector('.chat-select-current').textContent === ${literal(title)}`);
    }
    await click(attach);
    await until("window.voiceFixture.reads.length === 2");
    await evaluate("window.voiceFixture.reads[0].resolve('old')");
    await evaluate("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))");
    assert.equal(await evaluate("!!document.querySelector('.attachments.pending [aria-label=\"Remove old.png\"]')"), false);
    assert.ok(await evaluate(`document.querySelector('${attach}').disabled`), "A late result cannot unlock another read");
    await evaluate("window.voiceFixture.reads[1].reject('Clipboard fixture unavailable')");
    await until("document.body.innerText.includes('Clipboard fixture unavailable')");
    await until(`document.querySelector('${attach}:not(:disabled)')`);
    await click(attach);
    await until("window.voiceFixture.reads.length === 3");
    await click('[aria-label="Cancel clipboard attachment"]');
    await until("document.querySelector('.composer-row .primary:not(:disabled)')");
    await click(attach);
    await until("window.voiceFixture.reads.length === 4");
    await evaluate("window.voiceFixture.reads[2].reject('Cancelled read must stay silent')");
    await click('[aria-label="Cancel clipboard attachment"]');
    await until("document.querySelector('.composer-row .primary:not(:disabled)')");
    await click(attach);
    await until("window.voiceFixture.reads.length === 5");
    await evaluate("window.voiceFixture.reads[3].resolve('cancelled')");
    await evaluate("window.voiceFixture.reads[4].resolve('new')");
    await until("document.querySelector('.attachments.pending [aria-label=\"Remove new.png\"]')");
    assert.equal(await evaluate(input + ".value"), draft);
    assert.equal(await evaluate("document.body.innerText.includes('Cancelled read must stay silent')"), false);
    const id = await evaluate("window.voiceFixture.reads[0].id");
    assert.deepEqual(await evaluate("window.voiceFixture.finishes"), [
      {id, ticket:"old", save:false},
      {id, ticket:"cancelled", save:false},
      {id, ticket:"new", save:true},
    ]);
    await click(".composer-row .primary");
    await until("window.voiceFixture.submissions.length === 1");
    assert.deepEqual(await evaluate("window.voiceFixture.submissions"), [draft]);
    assert.deepEqual(await evaluate("window.voiceFixture.files"), ["new.png"]);
  });

  await check("local AI check-up requires consent and keeps its report private", async () => {
    await page.call("Page.navigate", {url:origin + voiceFixturePath + "?health"});
    const trigger = '[data-council-member="diagnostic"] .council-name-trigger';
    const action = '.council-control-action[aria-haspopup="dialog"]';
    const modal = 'dialog[aria-labelledby="local-check-title"]';
    await until(`location.search === '?health' && document.querySelector('${trigger}')`, 1500);
    for (const id of ["gpt", "paired"]) {
      await click(`[data-council-member="${id}"] .council-name-trigger`);
      await until("document.querySelector('.council-control-panel')");
      assert.equal(await evaluate("document.querySelector('.council-control-panel').innerText.includes('Check local AI')"), false);
      await key("Escape", 27);
      await until("!document.querySelector('.council-control-panel')");
    }
    const openCheck = async () => {
      await click(trigger);
      await until(`document.querySelector('${action}')`);
      await click(action);
      await until(`document.querySelector('${modal}[open]')`);
    };
    await openCheck();
    assert.match(await evaluate(`document.querySelector('${modal}').innerText`), /Check Fixture model.*on and idle/s);
    await key("Escape", 27);
    await until(`!document.querySelector('${modal}') && document.activeElement.matches('${trigger}')`);
    assert.deepEqual(await evaluate("window.voiceFixture.checks"), []);
    await openCheck();
    await click(modal + " .primary");
    await until("window.voiceFixture.checks.length === 1");
    assert.ok(await evaluate(`document.querySelector('${modal} .primary').disabled`));
    await evaluate("window.voiceFixture.rejectCheck('Fixture server unavailable')");
    await until(`document.querySelector('${modal} [role=alert]')?.innerText.includes('Fixture server unavailable')`);
    await click(modal + " .primary");
    await until("window.voiceFixture.checks.length === 2");
    await evaluate("window.voiceFixture.finishCheck('Local AI check: fixture <i>ready</i>')");
    await until(`document.querySelector('${modal} [role=status]')?.innerText.includes('<i>ready</i>')`);
    await click(modal + " .btn:not(.primary)");
    await until(`!document.querySelector('${modal}')`);
    assert.deepEqual(await evaluate("window.voiceFixture.checks"), [{id:"diagnostic"}, {id:"diagnostic"}]);
    assert.deepEqual(await evaluate("window.voiceFixture.submissions"), []);
    assert.deepEqual(await evaluate("window.voiceFixture.powerCalls"), []);
    assert.equal(await evaluate("document.body.innerText.includes('Local AI check: fixture')"), false);
  });

  for(const [width,height] of [[760,520],[1000,700]]) {
    for(const count of [4,6]) {
      await navigate(width,height,count);
      const label=`${count}members-${width}x${height}`;
      const naturalFit=await evaluate("document.querySelector('.sidebar').dataset.fit");
      for(let fit=0;fit<=4;fit++) {
        await check(`${label}-fit${fit}-all-usage`,async()=>{
          const metrics=await evaluate(`(() => {
            const sidebar=document.querySelector('.sidebar');sidebar.dataset.fit='${fit}';
            const box=element=>{const r=element.getBoundingClientRect();return {top:r.top,bottom:r.bottom,left:r.left,right:r.right,width:r.width,height:r.height};};
            const cards=[...document.querySelectorAll('.agent-list .agent')].map(card=>({
              name:card.querySelector('.agent-name').textContent,box:box(card),
              rows:[...card.querySelectorAll('.usage-row')].map(row=>({label:row.querySelector('.usage-name').textContent,visible:row.checkVisibility(),box:box(row)})),
              unavailable:[...card.querySelectorAll('.usage-unavailable')].map(element=>({visible:element.checkVisibility(),box:box(element)})),
              forecasts:[...card.querySelectorAll('.usage-forecast')].map(element=>({visible:element.checkVisibility(),box:box(element)})),
              details:[...card.querySelectorAll('.agent-kind,.usage-label small')].map(element=>({text:element.textContent,visible:element.checkVisibility(),box:box(element)})),
              meterVisible:card.querySelector('.usage-meter').checkVisibility(),scrollWidth:card.scrollWidth,clientWidth:card.clientWidth,
            }));
            return {fit:sidebar.dataset.fit,cards,documentWidth:document.documentElement.scrollWidth,viewport:innerWidth};
          })()`);
          assert.equal(metrics.fit,String(fit));
          assert.equal(metrics.cards.length,count);
          assert.equal(metrics.documentWidth,width,"document must not overflow horizontally");
          for(const [index,card] of metrics.cards.entries()) {
            assert.equal(card.rows.length,index===0?4:2,`${card.name}: complete usage rows`);
            assert.equal(card.meterVisible,true,`${card.name}: meter not hidden`);
            for(const row of card.rows) assert.ok(row.visible&&row.box.height>0,`${card.name}: ${row.label} remains visible`);
            for(const unavailable of card.unavailable) assert.ok(unavailable.visible&&unavailable.box.height>0,`${card.name}: unavailable state visible`);
            for(const forecast of card.forecasts) assert.ok(forecast.visible&&forecast.box.height>0,`${card.name}: reset forecast/history visible`);
            assert.ok(card.details.length > 0, `${card.name}: transport details fixture is present`);
            for(const detail of card.details) assert.ok(detail.visible&&detail.box.height>0,`${card.name}: ${detail.text} remains visible`);
            assert.ok(card.scrollWidth<=card.clientWidth+1,`${card.name}: card has no horizontal overflow`);
          }
          assert.equal(metrics.cards.at(-1).unavailable.length,2,"both missing usage periods are represented");
          assert.equal(metrics.cards[0].forecasts.length,1,"GPT forecast fixture reached the real card");
          assert.equal(metrics.cards[1].forecasts.length,1,"Claude reset history fixture reached the real card");
          return metrics;
        });
      }
      await evaluate(`document.querySelector('.sidebar').dataset.fit=${literal(naturalFit)}`);
      await check(`${label}-natural-scroll-and-footer`,async()=>{
        const metrics=await evaluate(`(() => {
          const list=document.querySelector('.agent-list');
          const box=element=>{const r=element.getBoundingClientRect();return {top:r.top,bottom:r.bottom,left:r.left,right:r.right,width:r.width,height:r.height};};
          const lastCard=[...list.querySelectorAll('.agent')].at(-1);
          const lastRow=[...lastCard.querySelectorAll('.usage-row')].at(-1);
          lastRow.scrollIntoView({block:'end',inline:'nearest'});
          return {fit:document.querySelector('.sidebar').dataset.fit,sidebar:box(document.querySelector('.sidebar')),list:box(list),
            lastRow:box(lastRow),lastRowVisible:lastRow.checkVisibility(),overflowY:getComputedStyle(list).overflowY,
            scrollTop:list.scrollTop,scrollHeight:list.scrollHeight,clientHeight:list.clientHeight,
            footer:box(document.querySelector('.sidebar-foot')),offButton:box(document.querySelector('.autorun-off')),
            footerLabels:[...document.querySelectorAll('.sidebar-actions button')].map(button=>({
              text:button.textContent.trim(),fits:button.scrollWidth<=button.clientWidth+1
            })),
            documentWidth:document.documentElement.scrollWidth,viewportWidth:innerWidth,viewportHeight:innerHeight};
        })()`);
        await writeFile(join(output,label+"-natural-metrics.json"),JSON.stringify(metrics,null,2)+"\n");
        assert.equal(metrics.overflowY,"auto","council gets its own scrollbar");
        assert.ok(metrics.scrollHeight>metrics.clientHeight+1,"fixture exceeds available council height");
        assert.ok(metrics.scrollTop>0,"council can actually scroll");
        assert.ok(metrics.lastRowVisible&&metrics.lastRow.top>=metrics.list.top-1&&metrics.lastRow.bottom<=metrics.list.bottom+1,"last unavailable usage row can be scrolled fully into view");
        assert.ok(metrics.footer.top>=metrics.sidebar.top&&metrics.footer.bottom<=metrics.sidebar.bottom+1,"PC pressure, Add, and Settings stay inside sidebar");
        assert.deepEqual(metrics.footerLabels.filter(label=>label.fits).map(label=>label.text),["Add","Modules","Settings"]);
        assert.ok(metrics.offButton.top>=0&&metrics.offButton.bottom<=metrics.viewportHeight&&metrics.offButton.left>=0&&metrics.offButton.right<=metrics.viewportWidth,"Auto-run off control stays on screen");
        assert.equal(metrics.documentWidth,width);
        await capture(label+"-scroll-bottom");
        return metrics;
      });
    }
  }

  // Start from a fresh empty conversation: no message, command box, or draft is required.
  await navigate(1000,700,4);
  const settingsTrigger = ".agent-gpt .council-name-trigger";
  const settingsPanel = ".council-control-panel";
  await check("council-card-hover-stays-open-across-the-gap-for-the-nested-model-picker", async () => {
    // Hosted Windows can default to reduced motion. Test animated hover explicitly;
    // the separate touch/reduced-motion case below still verifies the accessible variant.
    await page.call("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "no-preference" }] });
    assert.equal(await evaluate("matchMedia('(prefers-reduced-motion: reduce)').matches"), false);
    await move(await center(".agent-gpt .dot"));
    await until("document.querySelector('.council-control-panel')");
    const animation = await evaluate("({ panel: getComputedStyle(document.querySelector('.council-control-panel')).animationName," +
      "connector: getComputedStyle(document.querySelector('.council-control-popover'), '::before').animationName," +
      "heading: document.querySelector('.council-control-panel .card-writing-reserve')?.textContent," +
      "theme: document.documentElement.dataset.theme," +
      "focusStolen: document.activeElement.closest('.council-control-panel') !== null," +
      "legacyTrigger: !!document.querySelector('.council-control-trigger') })");
    assert.deepEqual(animation, {
      panel: "council-panel-open", connector: "chooser-link-side", heading: "ChatGPT settings",
      theme: "netrunner", focusStolen: false, legacyTrigger: false,
    });
    await until("getComputedStyle(document.querySelector('.council-control-panel')).clipPath === 'none'");
    const gap = await evaluate("(() => { const card = document.querySelector('.agent-gpt').getBoundingClientRect();" +
      "const panel = document.querySelector('.council-control-panel').getBoundingClientRect();" +
      "return { x: (card.right + panel.left) / 2, y: panel.top + 20 }; })()");
    const modelAction = await center(".council-control-action.model-picker-btn");
    await move(gap);
    await delay(80);
    await move(modelAction);
    await delay(380);
    assert.equal(await evaluate("document.querySelectorAll('.council-control-action').length"), 3);
    await mouseClick(modelAction);
    await until("document.querySelector('.picker-popover.model-popover') && document.querySelector('.council-control-panel')");
    await key("Escape", 27);
    await until("!document.querySelector('.picker-popover.model-popover') && document.querySelector('.council-control-panel')");
    await key("Escape", 27);
    await until("!document.querySelector(" + literal(settingsPanel) + ") && document.activeElement.matches(" + literal(settingsTrigger) + ")");
    await move({ x: 970, y: 40 });
    await move(await center(".agent-gpt .dot"));
    await until("document.querySelector('.council-control-panel')");
    await move({ x: 970, y: 40 });
    await until("!document.querySelector('.council-control-panel')");
    return animation;
  });

  await check("council-settings-keyboard-focus-and-nested-picker", async () => {
    await evaluate("document.querySelector(" + literal(settingsTrigger) + ").focus()");
    await key("Enter", 13, "\r");
    await until("document.activeElement.matches('.council-control-action.power')");
    await click(".council-control-action.model-picker-btn");
    await until("document.querySelector('.picker-popover.model-popover')");
    await key("Escape", 27);
    await until("!document.querySelector('.picker-popover.model-popover') && document.querySelector('.council-control-panel')");
    await key("Escape", 27);
    await until("!document.querySelector(" + literal(settingsPanel) + ") && document.activeElement.matches(" + literal(settingsTrigger) + ")");
    await key(" ", 32, " ");
    await until("document.activeElement.matches('.council-control-action.power')");
    await key("Escape", 27);
    await until("!document.querySelector('.council-control-panel')");
    return { activatedWithEnterAndSpace: true, focusReturned: true, pickerDismissedFirst: true };
  });

  await check("select-current-codex-and-claude-models", async () => {
    for (const [id, label, model] of [["gpt", "GPT-6.3 Astra", "gpt-6.3-astra"], ["claude", "Fable", "fable"]]) {
      await click(".agent-" + id + " .council-name-trigger");
      await until("document.querySelector('.council-control-panel')");
      await click(".council-control-action.model-picker-btn");
      await until("Array.from(document.querySelectorAll('.model-popover .picker-option')).some(b => b.textContent.includes(" + literal(label) + "))");
      await evaluate("Array.from(document.querySelectorAll('.model-popover .picker-option')).find(b => b.textContent.includes(" + literal(label) + ")).click()");
      await until("!document.querySelector('.model-popover')");
      await until("document.querySelector('.council-control-action.model-picker-btn')?.textContent.includes(" + literal(model) + ")");
      await key("Escape", 27);
      await move({x:970,y:40});
      await until("!document.querySelector('.council-control-panel')");
    }
    return { codex: "gpt-6.3-astra", claude: "fable" };
  });

  await check("escape-returns-focus-after-tabbing-into-a-hovered-council-panel", async () => {
    await navigate(1000,700,4);
    await move({ x: 970, y: 40 });
    await move(await center(".agent-gpt .dot"));
    await until("document.querySelector('.council-control-panel')");
    await evaluate(`(() => {
      const tabbable = Array.from(document.querySelectorAll('button, input, select, textarea, a[href], [tabindex]'))
        .filter(element => element.tabIndex >= 0 && !element.disabled && element.checkVisibility());
      const firstControl = tabbable.findIndex(element => element.matches('.council-control-action'));
      if (firstControl < 1) throw Error('Council panel has no tab predecessor');
      tabbable[firstControl - 1].focus();
    })()`);
    await key("Tab", 9);
    await until("document.activeElement.matches('.council-control-action.power')");
    await key("Escape", 27);
    await until("!document.querySelector(" + literal(settingsPanel) + ")");
    assert.equal(await evaluate("document.activeElement.matches(" + literal(settingsTrigger) + ")"), true);
    return { focusReturned: true };
  });

  await check("council-settings-touch-and-reduced-motion", async () => {
    await page.call("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    await page.call("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
    try {
      await page.call("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [await center(settingsTrigger)] });
      await page.call("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await until("document.querySelector('.council-control-panel')");
      const metrics = await evaluate("({ panel: getComputedStyle(document.querySelector('.council-control-panel')).animationName," +
        "connector: getComputedStyle(document.querySelector('.council-control-popover'), '::before').animationName," +
        "typed: !!document.querySelector('.council-control-panel .card-writing')," +
        "options: Array.from(document.querySelectorAll('.council-control-action'), button => button.getAttribute('aria-label')) })");
      assert.deepEqual(metrics, { panel: "none", connector: "none", typed: false,
        options: ["Stop ChatGPT in this chat", "Model picker for ChatGPT", "Access picker for ChatGPT"] });
      await page.call("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: 970, y: 40 }] });
      await page.call("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await until("!document.querySelector('.council-control-panel')");
      return metrics;
    } finally {
      await page.call("Emulation.setTouchEmulationEnabled", { enabled: false });
      await page.call("Emulation.setEmulatedMedia", { features: [] });
    }
  });

  await check("autorun-off-is-available-with-empty-conversation",async()=>{
    const metrics=await evaluate(`({offVisible:document.querySelector('.autorun-off').checkVisibility(),pressed:document.querySelector('.autorun-off').getAttribute('aria-pressed'),messages:document.querySelectorAll('.messages .msg').length,draft:document.querySelector('.composer-row textarea').value,sendDisabled:document.querySelector('.composer-row .primary').disabled,waitingBoxes:document.querySelectorAll('.autorun-chat').length,settings:window.fixture.settings,commands:window.fixture.commands})`);
    assert.equal(metrics.offVisible,true);assert.equal(metrics.messages,0);assert.equal(metrics.draft,"");
    assert.equal(metrics.sendDisabled,true);assert.equal(metrics.waitingBoxes,0);
    assert.equal(metrics.pressed,"false");
    assert.deepEqual(metrics.settings,[]);assert.deepEqual(metrics.commands,[]);
    return metrics;
  });
  await check("autorun-cancel-does-not-enable-or-run",async()=>{
    await click(".autorun-off");
    await until("document.querySelector('.autorun-overlay[role=dialog]')");
    const dialog=await evaluate("document.querySelector('.autorun-dialog').textContent");
    assert.match(dialog,/run automatically.+delete files.+rewrite Git history/,"destructive-command warning remains present");
    assert.match(dialog,/computer that owns the chat.+ordinary cloud AI requests.+connected computers/);
    assert.match(dialog,/Auto-continue can stay off.+local AI proposals still need Auto-continue/);
    assert.match(dialog,/Human-only, installation and administrator requests need your approval/);
    assert.equal(await evaluate("document.querySelector('.autorun-dialog .approve').textContent.trim()"),"Turn on auto-run");
    await capture("autorun-warning-empty-conversation");
    await click(".autorun-dialog .deny");
    await until("!document.querySelector('.autorun-overlay')");
    const metrics=await evaluate("({settings:window.fixture.settings,commands:window.fixture.commands,offVisible:document.querySelector('.autorun-off').checkVisibility()})");
    assert.deepEqual(metrics.settings,[]);assert.deepEqual(metrics.commands,[]);assert.equal(metrics.offVisible,true);
    return metrics;
  });
  await check("autorun-no-box-confirm-enables-without-running-command",async()=>{
    await click(".autorun-off");await until("document.querySelector('.autorun-overlay')");
    await click(".autorun-dialog .approve");await until("document.querySelector('.autorun-toggle')");
    const metrics=await evaluate("({settings:window.fixture.settings,commands:window.fixture.commands,on:window.fixture.on,dialog:!!document.querySelector('.autorun-overlay'),off:!!document.querySelector('.autorun-off')})");
    assert.equal(metrics.settings.length,1);assert.equal(metrics.settings[0].on,true);assert.ok(metrics.settings[0].conversation);
    assert.equal(metrics.settings[0].fullCapacityWorkspace,undefined);
    assert.deepEqual(metrics.commands,[]);assert.equal(metrics.on,true);assert.equal(metrics.dialog,false);assert.equal(metrics.off,false);
    assert.equal(await evaluate("document.querySelector('.autorun-toggle').getAttribute('aria-pressed')"),"true");
    assert.ok((await evaluate("document.querySelector('.autorun-toggle').textContent")).includes("auto-approve on"));
    await capture("autorun-on-empty-conversation");return metrics;
  });
  await check("autorun-stop-restores-off-without-running-command",async()=>{
    await click(".autorun-toggle");await until("document.querySelector('.autorun-off')");
    const metrics=await evaluate("({settings:window.fixture.settings,commands:window.fixture.commands,on:window.fixture.on,dialog:!!document.querySelector('.autorun-overlay')})");
    assert.deepEqual(metrics.settings.map(entry=>entry.on),[true,false]);assert.deepEqual(metrics.commands,[]);
    assert.equal(metrics.on,false);assert.equal(metrics.dialog,false);return metrics;
  });
  await check("autorun-failed-enable-keeps-off-and-shows-error",async()=>{
    await evaluate("window.fixture.failEnable=true");
    await click(".autorun-off");await until("document.querySelector('.autorun-overlay')");
    await click(".autorun-dialog .approve");
    await until("document.body.textContent.includes('fixture enable rejected') && document.querySelector('.autorun-off')");
    const metrics=await evaluate("({settings:window.fixture.settings,commands:window.fixture.commands,on:window.fixture.on,onButton:!!document.querySelector('.autorun-toggle'),dialog:!!document.querySelector('.autorun-overlay'),error:document.querySelector('.composer')?.textContent.includes('fixture enable rejected')})");
    assert.deepEqual(metrics.settings.map(entry=>entry.on),[true,false,true]);assert.deepEqual(metrics.commands,[]);
    assert.equal(metrics.on,false);assert.equal(metrics.onButton,false);assert.equal(metrics.dialog,false);assert.equal(metrics.error,true);
    await capture("autorun-enable-failure");return metrics;
  });
  for (const [name,autoContinue,mirror] of [
    ["owner-without-auto-continue",false,false],
    ["mirror-without-auto-continue",false,true],
    ["mirror-with-auto-continue",true,true],
  ]) {
    await navigate(1000,700,4,autoContinue,true,false,mirror);
    await check("autorun-"+name,async()=>{
      await click(".autorun-off");await until("document.querySelector('.autorun-overlay')");
      await click(".autorun-dialog .approve");await until("document.querySelector('.autorun-toggle')");
      const metrics=await evaluate("({text:document.querySelector('.autorun-toggle').textContent.trim(),title:document.querySelector('.autorun-toggle').title,pressed:document.querySelector('.autorun-toggle').getAttribute('aria-pressed'),on:window.fixture.on,commands:window.fixture.commands})");
      assert.ok(metrics.text.includes(mirror ? "Auto-run on here" : "auto-approve on"));
      assert.ok(metrics.title.includes(mirror ? "owns this chat" : "ordinary cloud AI requests"));
      assert.doesNotMatch(metrics.text,/paused/);
      assert.equal(metrics.pressed,"true");assert.equal(metrics.on,true);assert.deepEqual(metrics.commands,[]);
      await capture("autorun-"+name);return metrics;
    });
  }
  await check("global-always-run-keeps-mirror-review-tray-open", async () => {
    await navigate(1000, 700, 4, false, true, false, false, true);
    await until("document.querySelector('.request-tray.collapsed')");
    await navigate(1000, 700, 4, false, true, false, true, true);
    await until("document.querySelector('.request-tray:not(.collapsed)')");
    assert.deepEqual(await evaluate("[window.fixture.settings, window.fixture.commands]"), [[], []]);
  });
  await check("autorun-linked-chat-can-choose-a-local-project-without-granting-access", async () => {
    await navigate(1000, 700, 4, true, true, true);
    for (const pick of [1, 2]) {
      await click(".autorun-off");
      await until("document.querySelector('.autorun-dialog')");
      const warning = await evaluate("document.querySelector('.autorun-dialog').textContent");
      assert.match(warning, /Full capacity.*project folder.*this computer/i);
      assert.equal(await evaluate("!!document.querySelector('.autorun-dialog input[type=checkbox]')"), false);
      await click(".autorun-dialog .choose-project");
      await until(`window.fixture.picks === ${pick} && !document.querySelector('.autorun-dialog')`);
    }
    await until("document.querySelector('.folder[title=\"/projects/local-game\"]') && document.querySelector('.autorun-off')");
    await click(".autorun-off");
    await until("document.querySelector('.autorun-dialog input[type=checkbox]')");
    assert.equal(await evaluate("document.querySelector('.autorun-dialog input[type=checkbox]').checked"), false);
    assert.deepEqual(await evaluate("[window.fixture.settings, window.fixture.commands, window.fixture.fullCapacityWorkspace]"), [[], [], null]);
    await click(".autorun-dialog .deny");
  });
  await check("autorun-full-capacity-needs-an-explicit-project-grant", async () => {
    await navigate(1000, 700, 4);
    const settings = `button[title="Change this chat's Full capacity setting"]`;
    const checkbox = '.autorun-dialog input[type="checkbox"]';
    const checked = `document.querySelector(${literal(checkbox)})?.checked`;
    const settingsText = `document.querySelector(${literal(settings)})?.textContent.trim()`;

    await click(".autorun-off");
    await until(`${checked} === false`);
    await click(".autorun-dialog .approve");
    await until(`${settingsText} === 'Auto-run settings'`);

    await click(settings);
    await click(checkbox);
    assert.equal(await evaluate("window.fixture.fullCapacityWorkspace"), null);
    await click(".autorun-dialog .approve");
    await until(`${settingsText} === 'Full capacity on'`);

    await click(settings);
    await until(checked);
    await click(checkbox);
    await click(".autorun-dialog .approve");
    await until(`${settingsText} === 'Auto-run settings'`);
    assert.equal(await evaluate("!!document.querySelector('.autorun-toggle')"), true);

    await click(settings);
    await click(checkbox);
    await click(".autorun-dialog .approve");
    await until(`${settingsText} === 'Full capacity on'`);
    await click(".autorun-toggle");
    await until("document.querySelector('.autorun-off')");
    await click(".autorun-off");
    await until(`${checked} === false`);

    const {changes, commands, fullCapacityWorkspace} = await evaluate(`({
      changes: window.fixture.settings,
      commands: window.fixture.commands,
      fullCapacityWorkspace: window.fixture.fullCapacityWorkspace,
    })`);
    assert.equal(new Set(changes.map(change => change.conversation)).size, 1);
    assert.deepEqual(changes.map(change => [change.on, change.fullCapacityWorkspace]), [
      [true, undefined], [true, "/projects/image-service"], [true, undefined], [true, "/projects/image-service"], [false, undefined],
    ]);
    assert.equal(fullCapacityWorkspace, null);
    assert.deepEqual(commands, []);
    await click(".autorun-dialog .deny");
  });
  await check("fresh-profile-update-button-opens-an-empty-repository-dialog", async () => {
    await navigate(1000,700,4);
    await click(".update-control");
    await until("document.querySelector('.update-repository[open] input')");
    const dialog = await evaluate(`(() => {
      const form = document.querySelector('.update-repository[open]');
      return { value:form.querySelector('input').value, text:form.textContent,
        disabled:form.querySelector('[type=submit]').disabled, links:form.querySelectorAll('a').length };
    })()`);
    assert.equal(dialog.value, "");
    assert.equal(dialog.disabled, true);
    assert.equal(dialog.links, 0);
    assert.match(dialog.text, /repository you own/);
    await capture("empty-update-repository");
    await key("Escape", 27);
    await until("!document.querySelector('.update-repository[open]')");
  });
  await check("council-keeps-manual-scroll-while-hovered", async () => {
    await navigate(1000, 700, 6);
    const top = "document.querySelector('.agent-list').scrollTop";
    const over = "document.querySelector('.agents').matches(':hover')";
    await until("document.querySelector('.agent-list').scrollHeight > document.querySelector('.agent-list').clientHeight + 80");
    const point = await center(".agent-list");
    await move(point);
    await until(over);
    await page.call("Input.dispatchMouseEvent", { type: "mouseWheel", ...point, deltaX: 0, deltaY: 160 });
    await until(top + " > 40");
    await delay(250);
    const manual = await evaluate(top);
    // Moving from the cards to the Council header is still inside the box.
    await move(await center(".agents > .section-label"));
    await until(over);
    await delay(4300);
    const held = await evaluate(top);
    assert.ok(Math.abs(held - manual) <= 1, "the old idle timeout must not recenter under a stationary pointer");
    await move({ x: 840, y: 200 });
    await until("!" + over);
    await until(top + " < 2");
    return { manual, held, resumed: await evaluate(top) };
  });
  await check("linked-council-hover-pin-and-escape", async () => {
    await navigate(1100, 760, 6, true, true);
    const toggle = ".linked-council-toggle";
    const expanded = "document.querySelector('.linked-council-toggle').getAttribute('aria-expanded')";
    const shown = "document.querySelector('.linked-council-panel').checkVisibility()";
    const away = { x: 880, y: 200 };
    await until("document.querySelectorAll('.linked-council-row').length === 6");
    assert.equal(await evaluate(shown), false);
    const point = await center(toggle);
    await move(point);
    await until(shown);
    assert.deepEqual(await center(toggle), point, "preview must not move the trigger");
    await move(await center(".linked-council-row:first-child button"));
    assert.equal(await evaluate(shown), true);
    await move(away);
    await until(expanded + " === 'false'");
    await move(point);
    await mouseClick(point);
    await move(away);
    await until("document.querySelector('.linked-council-toggle[aria-pressed=true]')");
    assert.equal(await evaluate(shown), true);
    await capture("linked-council-pinned");
    await mouseClick(await center(toggle));
    await until("!" + shown);
    await key("Enter", 13, "\r");
    await until(shown);
    assert.deepEqual(await evaluate("window.fixture.switches"), []);
    await click(".linked-council-row:nth-child(2) button");
    await until("window.fixture.switches.length === 1");
    assert.deepEqual(await evaluate("window.fixture.switches"), [{node:"demo-node-win", agent:"claude", on:true}]);
    await evaluate("document.querySelector('.linked-council-row button').focus()");
    await key("Escape", 27);
    await until("!" + shown);
    assert.equal(await evaluate("document.activeElement.matches('.linked-council-toggle')"), true);
    return { agents:6, switches:1 };
  });
  for (const kind of ["red-team", "blue-team", "harness-list"]) {
    await check(kind + "-hover-and-pin", async () => {
      const toggle = "." + kind + "-toggle";
      const shown = "document.querySelector('." + kind + "-panel').checkVisibility()";
      const away = { x: 880, y: 200 };
      await move(away);
      await evaluate("document.querySelector('" + toggle + "').scrollIntoView({block:'nearest'})");
      await until("!" + shown);
      await move(await center(toggle));
      await until(shown);
      await move(away);
      await until("!" + shown);
      // Closing the hover panel can move the scroll container. Hit the visible control.
      await evaluate("document.querySelector('" + toggle + "').scrollIntoView({block:'center',behavior:'instant'})");
      await move(await center(toggle));
      await until(shown);
      await mouseClick(await center(toggle));
      await move(away);
      await until("document.querySelector('" + toggle + "[aria-pressed=true]')");
      assert.equal(await evaluate(shown), true);
      await capture(kind + "-pinned");
      await mouseClick(await center(toggle));
      await until("!" + shown);
    });
  }
  assert.deepEqual(runtimeErrors,[],"no browser runtime exceptions");
  assert.deepEqual(externalRequests,[],"demo stays local; no external page requests");
} catch(error) {
  failures.push({name:"harness",error:error.stack||String(error)});
  console.error(error);
} finally {
  page?.close();
  if(browser){await browser.call("Browser.close").catch(()=>{});browser.close();}
  if(chrome&&chrome.exitCode===null){
    await Promise.race([new Promise(resolveExit=>chrome.once("exit",resolveExit)),delay(3000)]);
    if(chrome.exitCode===null)chrome.kill();
  }
  await server.close();
  assert.equal(dirname(profile),output);assert.ok(basename(profile).startsWith("profile-"));
  await rm(profile,{recursive:true,force:true,maxRetries:5,retryDelay:300});
  const passed=failures.length===0&&runtimeErrors.length===0&&externalRequests.length===0;
  await writeFile(join(output,"results.json"),JSON.stringify({passed,repo,results,failures,runtimeErrors,externalRequests},null,2)+"\n");
  console.log(`${passed?"PASSED":"FAILED"}: ${results.filter(result=>result.passed).length}/${results.length} full-App checks. Evidence: ${output}`);
  if(!passed)process.exitCode=1;
}
