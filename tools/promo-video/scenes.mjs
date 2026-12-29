// The video, scene by scene. Each scene is one page load of the app's browser demo, playing one
// conversation from content.mjs; the narration lines it is cut to are in narration.json.
//
//   node scenes.mjs <scene> [<scene> ...]      PROMO_SCALE=1 for a quick draft

import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { record } from "./harness.mjs";
import { SCENES } from "./content.mjs";

const OUT = join(dirname(fileURLToPath(import.meta.url)), "out", process.env.PROMO_OUT ?? "scenes");
/** The words of a scripted line, without its task lines and cards: what is shown while it is written. */
const prose = (scene, index) => SCENES[scene].script[index].text.split("```")[0].replace(/^(TASK|BEYOND|WORKSPACE|REQUEST):.*$/gm, "").trim();
// A card that arrives is shown large beside the chat (the stage); the message keeps a stub of it.
const cardOf = (r, title) => r.app.locator(`.genui-stage .genui-card:has(.genui-title:text-is("${title}")), .msg .genui-card:has(.genui-body):has(.genui-title:text-is("${title}"))`).first();
const staged = (r) => r.app.locator(".genui-stage .genui-card").first();
const dialog = (r) => r.app.locator(".modal, [role=dialog]").last();
const ORDER = ["intro", "ask", "control", "film", "council", "local", "away", "work", "more", "link", "style", "news", "outro"];

export const scenes = {
  // 0. The question, and the name.
  intro: () => record({ name: "intro", stageOnly: true, outDir: OUT, scene: async (r) => {
    await r.setCursor(1700, 1000);
    await r.card({ kicker: "A local-first multi-agent AI mesh", title: "What if every AI you use worked in **the same room?**", sub: "On one project. On every computer you own.", size: 78 });
    await r.beat("intro1", async () => undefined, { gap: 0.5, lead: 0.5 });
    await r.card({ logo: true, kicker: "Version 0.5.9", title: "CONSILIUM", brand: true, sub: "A free, open source **council of minds**." });
    await r.beat("intro2", async () => undefined, { gap: 0.7, lead: 0.5 });
  } }),

  // 1. Four requests in plain words, and what comes back.
  ask: () => record({ name: "ask", given: SCENES.ask, outDir: OUT, scene: async (r) => {
    const say = (index) => prose("ask", index);
    await r.chapter("Ask for anything");
    await r.wait(0.5);
    await r.beat("ask1", async () => {
      await r.ask(SCENES.ask.script[0].text);
    });
    await r.beat("ask2", async () => {
      await r.deliver("gpt", say(1), { think: 1.0, write: 2.2 });
      await r.wait(0.8);
      const plot = cardOf(r, "Prototype week: Skylark against the airport").locator("svg").first();
      await r.move(plot, 0.8, { dx: -150, dy: -10 });
      await r.move(plot, 2.2, { dx: 200, dy: 20 });
    });
    await r.beat("ask3", async () => {
      const chart = cardOf(r, "Prototype week: Skylark against the airport");
      await r.click(chart.locator(".genui-series").nth(1), { after: 0.8 });
      await r.click(chart.locator(".genui-series").nth(1), { seconds: 0.15, after: 0.4 });
      const palette = chart.locator("button:text-matches('^Palette', 'i')");
      await r.click(palette, { after: 0.7 });
      await r.click(palette, { seconds: 0.1, after: 0.6 });
      await r.click(palette, { seconds: 0.1, after: 0.3 });
      await r.move(chart.locator("button:text-is('Export CSV')"), 0.5);
      await r.wait(0.5);
      await r.move(chart.locator("button:text-is('Export SVG')"), 0.4);
    });
    await r.beat("ask4", async () => {
      await r.ask(SCENES.ask.script[2].text);
      await r.deliver("gemini", say(3), { think: 0.5, write: 1.1, fresh: true });
      await r.network(4000);
      await r.wait(1.8);
      await r.deliver("claude", say(4), { think: 0.5, write: 1.1, fresh: true });
      await r.move(cardOf(r, "Road to launch day"), 0.8, { dy: 10 });
      await r.wait(1.0);
    });
    await r.beat("ask5", async () => {
      await r.ask(SCENES.ask.script[5].text);
      await r.deliver("grok", say(6), { think: 0.7, write: 1.4, fresh: true });
      await r.network(2500);
      await r.wait(0.8);
    });
    await r.beat("ask5b", async () => {
      const model = cardOf(r, "Skylark station");
      await r.drag(model.locator("canvas").first(), [[0, 0], [170, 10], [280, -30], [110, 25]], 3.2);
      await r.click(model.locator("button:text-is('Gale')"), { after: 1.3 });
      await r.click(model.locator("button:text-is('Wireframe')"), { after: 1.5 });
      await r.click(model.locator("button:text-is('Wireframe')"), { seconds: 0.15, after: 0.3 });
      await r.click(model.locator("button:text-is('Breeze')"), { seconds: 0.5, after: 0.4 });
      await r.reveal(model.locator("button:text-is('Export STL')"));
      await r.move(model.locator("button:text-is('Export STL')"), 0.6);
      await r.wait(0.4);
      await r.move(model.locator("button:text-is('Export glTF')"), 0.6);
      await r.wait(0.5);
    });
    await r.beat("ask6", async () => {
      await r.ask(SCENES.ask.script[7].text);
      await r.deliver("claude", say(8), { think: 0.4, write: 0.8, fresh: true });
      const poll = cardOf(r, "Housing colour");
      await r.click(poll.locator(".genui-option").first(), { seconds: 0.5, after: 0.25 });
      await r.click(poll.locator("button:text-is('Send vote')"), { seconds: 0.4, after: 0.8 });
    });
    await r.beat("ask6b", async () => {
      for (const [agent, index, hold] of [["gpt", 10, 1.3], ["deepseek", 11, 1.5], ["llama", 12, 1.2], ["gemini", 13, 1.1], ["gemini", 14, 1.2]]) {
        await r.deliver(agent, say(index), { think: 0.25, write: 0.4, fresh: true });
        if (index === 11) await r.network(1500);
        await r.wait(hold);
      }
    });
    await r.beat("ask6c", async () => {
      await r.deliver("claude", say(15), { think: 0.3, write: 0.6, fresh: true });
      await r.wait(1.2);
      await r.scroll(r.app.locator(".genui-stage"), 380, 2.2);
      await r.wait(1.0);
    });
    await r.wait(0.5);
  } }),

  // 2. Commands, changes and requests wait for the person.
  control: () => record({ name: "control", given: SCENES.control, query: "?scene=script&step=2", outDir: OUT, scene: async (r) => {
    const say = (index) => prose("control", index);
    await r.chapter("You stay in control");
    await r.wait(0.4);
    await r.beat("cmd1", async () => {
      const box = r.app.locator(".command-head").first();
      await r.zoom(1.3, box, 0.8);
      await r.move(box.locator("button:text-is('Edit')"), 0.7);
      await r.wait(0.5);
      await r.move(box.locator("button:text-is('Deny')"), 0.5);
      await r.wait(0.5);
      await r.click(box.locator("button:text-is('Run')"), { seconds: 0.6, after: 0.4 });
      await r.hold(2.7);
    });
    await r.beat("cmd2", async () => {
      await r.wait(1.2);
      await r.zoom(1, null, 0.7);
      await r.deliver("claude", say(3), { think: 0.5, write: 1.0 });
      await r.wait(1.4);
      await r.deliver("gpt", say(4), { think: 0.5, write: 0.9, fresh: true });
      const diff = cardOf(r, "Sampling: proposed changes");
      await r.click(diff.locator("button:text-is('Accept')").first(), { seconds: 0.6, after: 0.3 });
      await r.click(diff.locator("button:text-is('Reject')").nth(1), { seconds: 0.5, after: 0.3 });
      await r.click(diff.locator("button:text-is('Send decisions')"), { seconds: 0.5, after: 0.6 });
    });
    await r.beat("cmd3", async () => {
      await r.deliver(null);
      await r.deliver("claude", say(6), { think: 0.5, write: 0.9 });
      await r.wait(0.8);
      await r.click(r.app.locator("button:has-text('Waiting for you')").first(), { after: 0.9 });
      await r.move(dialog(r).locator("button:text-is('Show in chat')").first(), 0.6);
      await r.wait(0.9);
      await r.click(dialog(r).locator("button:text-is('Close')"), { seconds: 0.5, after: 0.4 });
      await r.click(r.app.locator(".request-actions button.approve").last(), { seconds: 0.7, after: 1.0 });
    });
    await r.beat("cmd4", async () => {
      await r.click(r.app.locator("button:has-text('Auto-run / auto-approve')").first(), { after: 0.8 });
      await r.wait(2.2);
      await r.click(r.app.locator("button:text-matches('^Turn on Auto-run$', 'i')"), { seconds: 0.8, after: 1.0 });
      await r.move(r.app.locator("button:has-text('Auto-run')").first(), 0.5);
    });
    await r.wait(0.5);
  } }),

  // 3. One prompt to a film.
  film: () => record({ name: "film", given: SCENES.film, outDir: OUT, scene: async (r) => {
    const say = (index) => prose("film", index);
    await r.chapter("From one prompt");
    await r.wait(0.4);
    await r.beat("big1", async () => {
      await r.ask(SCENES.film.script[0].text);
      await r.deliver("claude", say(1), { think: 0.6, write: 0.9 });
      await r.wait(1.6);
      await r.deliver("grok", say(2), { think: 0.4, write: 0.8, fresh: true });
      await r.network(2500);
      await r.wait(1.2);
      await r.deliver("gemini", say(3), { think: 0.4, write: 0.8, fresh: true });
      await r.network(2500);
      await r.drag(cardOf(r, "The meadow set").locator("canvas").first(), [[0, 0], [-160, 20], [-260, -10]], 2.4);
    });
    await r.beat("big2", async () => {
      await r.deliver("claude", say(4), { think: 0.4, write: 0.8, fresh: true });
      await r.network(3000);
      await r.wait(0.8);
      await r.click(staged(r).locator("button:text-is('Storyboard')"), { after: 1.8 });
      await r.click(staged(r).locator("button:text-is('Storyboard')"), { seconds: 0.2, after: 0.3 });
    });
    await r.beat("big3", async () => {
      await r.deliver("deepseek", say(5), { think: 0.4, write: 0.8, fresh: true });
      await r.network(3000);
      await r.click(staged(r).locator("button:text-matches('Play')").first(), { seconds: 0.6, after: 0.2 });
      await r.move({ x: 1130, y: 640 }, 0.8);
      await r.hold(4.2);
    });
    await r.beat("big4", async () => {
      await r.hold(3.4);
      await r.reveal(staged(r).locator("button:text-is('Export video')"));
      await r.move(staged(r).locator("button:text-is('Export video')"), 0.7);
      await r.wait(0.8);
    });
    await r.wait(0.4);
  } }),

  // 4. Who is in the council, and how they share one job.
  council: () => record({ name: "council", given: SCENES.council, query: "?scene=script&step=8", outDir: OUT, scene: async (r) => {
    const say = (index) => prose("council", index);
    await r.chapter("The council");
    await r.wait(0.4);
    await r.beat("council1", async () => {
      await r.zoom(1.5, { x: 190, y: 330 }, 0.8);
      await r.move(r.app.locator("button.council-name-trigger:text-is('ChatGPT')"), 0.8, { dx: 60, dy: 22 });
      await r.wait(1.2);
      await r.zoom(1, null, 0.6);
      await r.click(r.app.locator("button.btn.ghost:text-matches('^add$', 'i')"), { after: 0.8 });
      await r.click(r.app.locator("button:has-text('Add an AI')").first(), { seconds: 0.5, after: 1.0 });
      await r.scroll(dialog(r), 260, 1.6);
      await r.wait(1.4);
      await r.key("Escape", 0.3);
      await r.key("Escape", 0.3);
    });
    await r.beat("council2", async () => {
      await r.click(r.app.locator("button.task-chip"), { after: 0.6 });
      for (const [agent, index] of [["claude", 7], ["gpt", 8], ["grok", 9], ["deepseek", 10]]) {
        await r.deliver(agent, say(index), { think: 0.2, write: 0.5 });
        await r.wait(0.3);
      }
      await r.deliver(null);
      await r.deliver("claude", say(12), { think: 0.3, write: 0.7 });
      await r.wait(0.8);
      await r.click(r.app.locator("button.task-chip"), { seconds: 0.4, after: 0.3 });
    });
    await r.beat("council3", async () => {
      await r.reveal(r.app.locator("button.council-name-trigger:text-is('Claude')"));
      await r.click(r.app.locator("button.council-name-trigger:text-is('Claude')"), { after: 0.9 });
      await r.click(r.app.locator("text=Default model").first(), { seconds: 0.6, after: 1.4 });
      await r.click(r.app.locator("text=Edit project").last(), { seconds: 0.6, after: 1.4 });
      await r.key("Escape", 0.2);
      await r.key("Escape", 0.2);
    });
    await r.beat("council4", async () => {
      await r.click(r.app.locator("button.link:text-is('usage')"), { after: 1.3 });
      await r.click(r.app.locator("button:text-matches('^scorecard$', 'i')"), { seconds: 0.6, after: 2.4 });
      await r.key("Escape", 0.3);
      await r.key("Escape", 0.3);
    });
    await r.beat("council5", async () => {
      await r.zoom(1.55, { x: 200, y: 520 }, 0.8);
      await r.click(r.app.locator("button.council-section-toggle:has-text('Red Team AI')"), { after: 1.0 });
      await r.click(r.app.locator("button.pilot-trigger").first(), { seconds: 0.7, after: 0.9 });
      await r.click(r.app.locator("button.council-control-action:has-text('Llama 3')").last(), { seconds: 0.6, after: 1.3 });
      await r.key("Escape", 0.3);
      await r.click(r.app.locator("button.council-section-toggle:has-text('Red Team AI')"), { seconds: 0.5, after: 0.6 });
      await r.click(r.app.locator("button.council-section-toggle:has-text('Harnesses')"), { seconds: 0.6, after: 0.8 });
      await r.click(r.app.locator("button.council-name-trigger:has-text('SwitchBlade')"), { seconds: 0.6, after: 1.0 });
      await r.move(r.app.locator("button.council-control-action:has-text('Llama 3')").last(), 0.6);
      await r.zoom(1, null, 0.6);
      await r.click(r.app.locator("button.council-control-action:has-text('Llama 3')").last(), { seconds: 0.3, after: 1.2 });
      await r.click(r.app.locator("textarea[placeholder^='Try 17.5%']"), { seconds: 0.6, after: 0.1 });
      await r.type("Check the storm alert thresholds against last week's gusts.", { cps: 40 });
      await r.move(r.app.locator("button:text-matches('^Run harness$', 'i')"), 0.6);
      await r.wait(1.0);
    });
    await r.wait(0.5);
  } }),

  // 5. A local model kept on the request.
  local: () => record({ name: "local", given: SCENES.local, query: "?scene=script&step=2", outDir: OUT, scene: async (r) => {
    const say = (index) => prose("local", index);
    await r.chapter("Local AI");
    await r.wait(0.4);
    await r.beat("local1", async () => {
      await r.deliver("llama", "", { think: 0.8 });
      await r.click(r.app.locator(".command-head button:text-is('Run')").first(), { seconds: 0.7, after: 0.4 });
      await r.hold(2.8);
      await r.deliver("llama", say(4), { think: 0.5, write: 0.9 });
      await r.wait(0.5);
      await r.deliver(null);
      await r.wait(0.4);
      await r.deliver("llama", "", { think: 0.5 });
      await r.wait(0.5);
      await r.deliver(null);
      await r.wait(1.0);
    });
    await r.beat("local2", async () => {
      await r.deliver("llama", say(8), { think: 0.5, write: 1.6 });
      await r.wait(0.8);
      await r.deliver(null);
      await r.deliver("gpt", say(10), { think: 0.5, write: 1.0 });
      await r.wait(0.6);
    });
    await r.beat("local3", async () => {
      await r.wait(0.5);
      await r.click(r.app.locator("button.local-ai-preferences-trigger"), { after: 1.4, follow: true });
      await r.click(r.app.locator("button:text-matches('^Scan installed models$', 'i')"), { seconds: 0.7, after: 2.2 });
      await r.reveal(r.app.locator("button:text-matches('^Show the work log$', 'i')"));
      await r.click(r.app.locator("button:text-matches('^Show the work log$', 'i')"), { seconds: 0.7, after: 2.6 });
      await r.key("Escape", 0.3);
      await r.key("Escape", 0.3);
    });
    await r.beat("local4", async () => {
      await r.click(r.app.locator("button:text-matches('^settings$', 'i')"), { after: 0.8 });
      await r.reveal(r.app.locator("button:text-matches('^Rule books', 'i')"));
      await r.click(r.app.locator("button:text-matches('^Rule books', 'i')"), { seconds: 0.7, after: 1.5 });
      await r.scroll(dialog(r), 320, 1.6);
      await r.wait(1.2);
    });
    await r.wait(0.4);
  } }),

  // 6. Work that goes on without you.
  away: () => record({ name: "away", given: SCENES.ask, query: "?scene=script&step=99", outDir: OUT, scene: async (r) => {
    await r.chapter("While you're away");
    await r.wait(0.4);
    await r.beat("away1", async () => {
      await r.click(r.app.locator("button.mission-open:text-matches('^mission$', 'i')"), { after: 0.9 });
      await r.move(r.app.locator("button:text-matches('^Short film$', 'i')"), 0.6);
      await r.move(r.app.locator("button:text-matches('^App, from idea to release$', 'i')"), 0.7);
      await r.click(r.app.locator("textarea[placeholder^='Build a landing']"), { seconds: 0.5, after: 0.1 });
      await r.type("Write the Skylark setup guide, with a photo for every step.", { cps: 44 });
      await r.click(r.app.locator("textarea[placeholder^='The page is at']"), { seconds: 0.4, after: 0.1 });
      await r.type("docs/setup.md has 14 steps", { cps: 44 });
      await r.key("Enter", 0.05);
      await r.type("Every step links a photo", { cps: 44 });
      await r.key("Enter", 0.05);
      await r.type("npm test passes", { cps: 44 });
      await r.move(r.app.locator("button:text-matches('^Start mission$', 'i')"), 0.6);
    });
    await r.beat("away2", async () => {
      await r.click(r.app.locator("button:text-matches('^Night shift: a list', 'i')"), { seconds: 0.6, after: 1.2 });
      await r.scroll(dialog(r), 520, 2.0);
      await r.wait(1.0);
      await r.click(r.app.locator("button:text-is('See the changes')").first(), { seconds: 0.7, after: 2.5 });
      await r.scroll(dialog(r), 300, 1.4);
    });
    await r.beat("away3", async () => {
      await r.key("Escape", 0.3);
      await r.key("Escape", 0.3);
      await r.click(r.app.locator("button:has-text('Research')").first(), { after: 0.9 });
      await r.click(r.app.locator(".task-tree-action:has-text('Claude')").last(), { seconds: 0.5, after: 1.3 });
      await r.key("Escape", 0.3);
      await r.key("Escape", 0.3);
      await r.click(r.app.locator("button:text-is('Ctrl+K')"), { seconds: 0.6, after: 0.7 });
      await r.click(r.app.locator("text=Catch Me Up").first(), { seconds: 0.5, after: 2.0 });
    });
    await r.wait(0.4);
  } }),

  // 7. The workspace beside the chat, search, and the tools in Settings.
  work: () => record({ name: "work", given: SCENES.work, query: "?scene=script&step=1", outDir: OUT, scene: async (r) => {
    const say = (index) => prose("work", index);
    await r.chapter("Workspace");
    await r.wait(0.4);
    await r.beat("work1", async () => {
      await r.deliver("gemini", say(1), { think: 0.5, write: 1.0 });
      await r.wait(1.2);
      await r.click(r.app.locator("button:text-is('Allow')"), { seconds: 0.8, after: 1.2 });
      await r.deliver("llama", say(2), { think: 0.4, write: 0.9 });
      await r.wait(1.0);
      await r.click(r.app.locator("input[placeholder^='Web address']"), { seconds: 0.6, after: 0.1 });
      await r.type("map 60.39, 5.32", { cps: 30 });
      await r.click(r.app.locator("button:text-matches('^open$', 'i')"), { seconds: 0.4, after: 0.5 });
      await r.network(4000);
      await r.wait(1.5);
    });
    await r.beat("work2", async () => {
      await r.click(r.app.locator("button:text-matches('^search$', 'i')"), { after: 0.5 });
      await r.type("task board", { cps: 16 });
      await r.wait(1.3);
      await r.key("Escape", 0.3);
      await r.click(r.app.locator("button:text-is('Ctrl+K')"), { seconds: 0.5, after: 1.6 });
      await r.key("Escape", 0.2);
    });
    await r.beat("work3", async () => {
      await r.click(r.app.locator("button:text-matches('^settings$', 'i')"), { after: 0.7 });
      const tools = r.app.locator("h3:text-is('Tools and terminal')");
      await r.zoom(1.45, tools, 0.8);
      await r.click(r.app.locator("summary:text-is('MCP servers')"), { seconds: 0.6, after: 1.3 });
      await r.click(r.app.locator("summary:text-is('MCP servers')"), { seconds: 0.2, after: 0.3 });
      await r.reveal(r.app.locator("summary:text-is('App harness')"));
      await r.click(r.app.locator("summary:text-is('App harness')"), { seconds: 0.6, after: 1.6 });
      await r.zoom(1, null, 0.7);
    });
    await r.wait(0.4);
  } }),

  // 7b. The menus not yet opened.
  more: () => record({ name: "more", given: SCENES.ask, query: "?scene=script&step=99", outDir: OUT, scene: async (r) => {
    await r.chapter("More menus");
    await r.wait(0.4);
    await r.beat("more1", async () => {
      await r.click(r.app.locator("button:text-matches('^modules$', 'i')"), { after: 2.0 });
      await r.key("Escape", 0.3);
      await r.click(r.app.locator("button.btn.ghost:text-matches('^add$', 'i')"), { seconds: 0.5, after: 0.8 });
      await r.move(r.app.locator("button:has-text('Connect a device')").first(), 0.5);
      await r.move(r.app.locator("button:has-text('Add new harnesses')").first(), 0.5);
      await r.wait(0.6);
      await r.key("Escape", 0.3);
      await r.click(r.app.locator("button.system-status"), { seconds: 0.6, after: 2.4 });
      await r.key("Escape", 0.2);
      // The pointer leaves the status box, or its hover card stays over the buttons beside it.
      await r.move({ x: 1000, y: 330 }, 0.5);
    });
    await r.beat("more2", async () => {
      await r.click(r.app.locator("button:has-text('Add button/feature')").first(), { after: 0.6 });
      await r.click(r.app.locator(".feature-request-modal input").first(), { seconds: 0.4, after: 0.1 });
      await r.type("Storm banner", { cps: 30 });
      await r.click(r.app.locator(".feature-request-modal textarea").first(), { seconds: 0.4, after: 0.1 });
      await r.type("Show a red banner above the chat when any station reports gusts over 60 km/h.", { cps: 48 });
      await r.wait(0.5);
      await r.click(r.app.locator(".feature-request-modal button:text-matches('^cancel$', 'i')"), { seconds: 0.5, after: 0.3 });
      await r.click(r.app.locator("button:has-text('Check for update')").first(), { seconds: 0.6, after: 2.2 });
      await r.key("Escape", 0.3);
    });
    await r.wait(0.4);
  } }),

  // 8. Linked computers and messages from a phone.
  link: () => record({ name: "link", given: SCENES.film, query: "?scene=script&step=99", outDir: OUT, scene: async (r) => {
    await r.chapter("Every computer");
    await r.wait(0.4);
    await r.beat("link1", async () => {
      await r.click(r.app.locator("button.link-indicator"), { after: 1.2 });
      await r.move(r.app.locator(".link-modal >> text=Direct Computer-to-Computer Link").first(), 0.7);
      await r.wait(0.8);
      await r.reveal(r.app.locator(".link-modal button:has-text('Generate 6-Digit Pairing Code')"));
      await r.click(r.app.locator(".link-modal button:has-text('Generate 6-Digit Pairing Code')"), { seconds: 0.7, after: 2.2 });
    });
    await r.beat("link2", async () => {
      await r.scroll(r.app.locator(".link-modal"), 300, 1.6);
      await r.wait(2.0);
      await r.key("Escape", 0.4);
      await r.zoom(1.5, { x: 1380, y: 110 }, 0.7);
      await r.click(r.app.locator("button.msg-indicator"), { seconds: 0.7, after: 2.2 });
      await r.zoom(1, null, 0.6);
    });
    await r.wait(0.4);
  } }),

  // 9. Themes, voice, and the menu out of the way.
  style: () => record({ name: "style", given: SCENES.ask, query: "?scene=script&step=99", outDir: OUT, scene: async (r) => {
    await r.chapter("Make it yours");
    await r.wait(0.4);
    const theme = async (name, hold) => {
      await r.click(r.app.locator("button:text-matches('^settings$', 'i')"), { seconds: 0.5, after: 0.5 });
      await r.click(r.app.locator(`button.theme-card:has-text("${name}")`), { seconds: 0.5, after: 0.7 });
      await r.click(r.app.locator("button:text-matches('^done$', 'i')"), { seconds: 0.5, after: hold });
    };
    await r.beat("style1", async () => {
      await theme("GlassOS", 0.9);
      await theme("Retro '84", 0.9);
      await theme("Netrunner", 0.6);
    });
    await r.beat("style2", async () => {
      await r.click(r.app.locator("button[title='Switch to voice chat']"), { after: 2.0 });
      await r.click(r.app.locator("button:text-matches('^hide$', 'i')"), { seconds: 0.7, after: 1.6 });
      await r.click(r.app.locator("button.menu-return"), { seconds: 0.6, after: 0.8 });
    });
    await r.wait(0.4);
  } }),

  // 10. The rest of what 0.5.9 changed.
  news: () => record({ name: "news", stageOnly: true, outDir: OUT, scene: async (r) => {
    await r.setCursor(1700, 1000);
    await r.card({ kicker: "Also in 0.5.9", title: "Fixes you will **feel**", size: 70, stagger: 2.4, rows: [
      ["Auto-run approvals", "survive busy turns and restarts"],
      ["Unanswered requests", "survive a deleted message"],
      ["Failed local checks", "stay on the task they belong to"],
      ["Windows check reporting", "is back, with links to job logs"],
    ] });
    await r.beat("new1", async () => undefined, { gap: 0.6, lead: 0.9 });
  } }),

  // 11. Where to get it.
  outro: () => record({ name: "outro", stageOnly: true, outDir: OUT, scene: async (r) => {
    await r.setCursor(1700, 1000);
    await r.card({ logo: true, title: "Free. Open source. **Local-first.**", size: 76, sub: "Your conversations stay on your computers.", pills: ["Windows", "macOS", "Linux", "MIT licence"], stagger: 0.25 });
    await r.beat("outro1", async () => undefined, { gap: 0.5, lead: 0.5 });
    await r.card({ kicker: "Convene your council", title: "CONSILIUM", brand: true, url: "github.com/Ag3nt47/consilium-ai",
      fine: "Recorded in Consilium 0.5.9's built-in demo workspace. The conversations and data are scripted samples; every card, menu and control is the app's own." });
    await r.beat("outro2", async () => undefined, { gap: 3.2, lead: 0.6 });
  } }),
};

const wanted = process.argv.slice(2).flatMap((name) => (name === "all" ? ORDER : [name]));
for (const name of wanted) {
  if (!scenes[name]) { console.error(`No scene named ${name}. There are: ${ORDER.join(", ")}`); process.exit(1); }
  await scenes[name]();
}
