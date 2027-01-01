import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";
const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-scene-"));
const server = await createServer({
  cacheDir, optimizeDeps: {noDiscovery:true,include:["react","react-dom","react-dom/client","react/jsx-dev-runtime","react/jsx-runtime"]},
  logLevel: "error", server:{host:"127.0.0.1",port:0,strictPort:false,hmr:false},
  plugins: [{ name:"scene-reply", enforce:"pre",
    transform(_,id) {
      id = id.replaceAll("\\", "/");
      if(id.endsWith("/src/api.ts")) return 'export const IN_APP=true; export const api={aureliaSceneBus:async()=>({url:"ws://127.0.0.1:8765",token:"dummy"})};';
      if(!id.endsWith("/src/main.tsx"))return;
      return `
      import React from "react";
      import {createRoot} from "react-dom/client";
      import {SceneChip,useAureliaScenes} from "./SceneChip";
      import {sceneReply} from "./scene.mjs";
      const send = event => window.bus.onmessage({data:JSON.stringify(event)});
      window.hud = [];
      window.deliveries = [];
      window.off = ["gpt"];
      window.WebSocket = class {
        constructor(){window.bus=this;queueMicrotask(()=>this.onopen());}
        send(body){const m=JSON.parse(body); if(m.type==="HELLO") send({type:"WELCOME",hud_online:true}); else window.hud.push(m);}
        close(){this.onclose()}
      }
      const fence=String.fromCharCode(96).repeat(3);
      const source=JSON.stringify({type:"SCENE_SPAWN",storyline_id:"trip",windows:[{id:"deck",title:"Place",component:"action_deck",payload:{actions:[{id:"go",label:"Ask @everyone"}]}}]});
      const event={id:"e1",sender:"gpt",conversation:"home",kind:"message",text:[fence+"scene",source,fence].join("\\n"),ts:Date.now(),seq:1};
      const source2=source.replace("deck\\\"","second\\\"");
      const events=[event,{...event,sender:"claude",text:[fence+"scene",source2,fence].join("\\n"),id:"e2",seq:2}];
      const client={
        getCouncil:async()=>({members:["gpt","claude"]}),
        switchedOff:async()=>window.off,
        load:async c=>{if(c!=="home")throw Error("wrong chat");if(window.delay)await new Promise(done=>window.release=done);return events;}
      };
      window.choose=(windowId="deck")=> send({type:"USER_ACTION",storyline_id:window.hud[0].storyline_id,source_window:windowId,action_id:"go"});
      window.closeDeck=()=>send({type:"WINDOW_CLOSED",storyline_id:window.hud[0].storyline_id,window_id:"second"});
      window.dropHud=()=>{window.dropped=window.bus;window.bus.close();};
      function Fixture({away}){
        useAureliaScenes(away?[]:events,away?"away":"home",false,async(c,choice,stillOpen)=>{
          const reply=await sceneReply(client,c,choice,["gpt","claude"]);
          if(!stillOpen())throw Error("window closed");
          window.deliveries.push({c,...reply});
        });
        return <SceneChip source={source} eventId="e1" conversation="home"/>;
      }
      const root=createRoot(document.getElementById("root"));
      window.show=away=>root.render(<Fixture away={away}/>);
      window.show(false);
      `;
    }}]
});
let browser;
try{
  await server.listen();
  browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH||undefined});
  const page=await browser.newPage();
  page.on("pageerror",error=>console.error(error.message));
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`,{waitUntil:"commit"});
  await page.waitForFunction(()=>window.hud?.length===2,null,{timeout:90000});
  await page.evaluate(()=>window.choose());
  await page.getByRole("status").filter({hasText:/unavailable/}).waitFor();
  assert.deepEqual(await page.evaluate(()=>window.deliveries),[]);
  await page.evaluate(()=>{window.show(true);window.off=[];});
  await page.evaluate(()=>window.choose());
  await page.waitForFunction(()=>window.deliveries.length===1);
  const [entry]=await page.evaluate(()=>window.deliveries);
  assert.equal(entry.c,"home");assert.deepEqual(entry.to,["gpt"]);
  assert.deepEqual(entry.line.match(/@[\w-]+/g),["@gpt"]);
  // A live HUD loss must revoke stale scene ownership before a reconnect.\n  await page.evaluate(()=>window.dropHud());\n  await page.getByRole("status").filter({hasText:/Aurelia is not running/}).waitFor();\n  const beforeDisconnect = await page.evaluate(()=>window.deliveries.length);\n  await page.evaluate(()=>window.choose());\n  await page.waitForTimeout(50);\n  assert.equal(await page.evaluate(()=>window.deliveries.length), beforeDisconnect);\n  await page.waitForFunction(()=>window.bus !== window.dropped, null, {timeout:10_000});\n  await page.getByRole("button",{name:"Show in Aurelia"}).click();\n  await page.waitForFunction(()=>window.hud.length===3);\n  await page.evaluate(()=>{window.choose();window.delay=true;window.choose("second");});
  await page.waitForFunction(()=>!!window.release);
  await page.evaluate(()=>{window.closeDeck();window.release();});
  await page.getByRole("status").filter({hasText:/window closed/}).waitFor();
  assert.equal(await page.evaluate(()=>window.deliveries.length),1);
  console.log("Browser passed switched-off author, HUD disconnect/reconnect ownership reset, retry, mixed-author routing, duplicate prevention and closed-during-load denial.");
} finally {
  await browser?.close(); await server.close(); await rm(cacheDir,{recursive:true,force:true});
}
