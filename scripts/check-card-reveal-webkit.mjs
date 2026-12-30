import assert from "node:assert/strict";
import { mkdir, mkdtemp, realpath, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const root = resolve(process.argv[2] ?? process.cwd());
const { NETRUNNER_LINE_MS, NETRUNNER_BOX_MS, NETRUNNER_CONTENT_START_MS } = await import(pathToFileURL(join(root, "src/card-writing.mjs")).href);
const report = process.env.CONSILIUM_CARD_REVEAL_REPORT;
const modulePath = process.env.CONSILIUM_PLAYWRIGHT_MODULE;
const results = [];
let server, browser, cache, cachePrefix;

const fixturePath = "/__card-reveal-webkit__.html";
const productionCssPath = "/__card-reveal-production__.css";
const conversation = "00000000-0000-4000-8000-000000000001";
const historyText = "Historical fixture reply stays still";
const replyText = "Fresh fixture reply reserves its complete layout before the visual text is painted and remains readable when its content wraps at narrow widths.";
const humanText = "Fresh fixture human message appears from the accepted send before its matching live event arrives.";
const systemText = "Fresh fixture Consilium note shows the complete local status while its visual text writes into place.";
const commandResult = "PowerShell fixture output remains visible after completion.";
const awayText = "Fresh arrival while the reader is reviewing an older message.";
const activityDetail = "Long activity detail " + "UnbrokenFixtureTrace".repeat(12);
const activityFixtures = [
  { id: "gpt", name: "ChatGPT", kind: "reading", label: "Inspecting the viewport", color: "#38bdf8", completed: 1 },
  { id: "claude", name: "Claude", kind: "coding", label: "Editing the layout", color: "#34d399", completed: 3 },
  { id: "gemini", name: "Gemini", kind: "running", label: "Checking the results", color: "#fbbf24", completed: 2 },
];
const event = {
  id: "1b044564-3bdd-4eed-8994-de11e917fc02",
  conversation,
  seq: 99991,
  sender: "claude",
  kind: "message",
  requests: [],
  add_ai: [],
  to: [],
  text: [
    replyText, "", "\x60\x60\x60powershell",
    "Write-Output 'fixture first line'",
    "  Write-Output 'fixture second line'",
    "\x60\x60\x60", "", "\x60\x60\x60material",
    JSON.stringify({ version: 1, title: "Fixture module", format: "text", content: "Inert local fixture" }),
    "\x60\x60\x60",
  ].join("\n"),
};

const fixture = '<!doctype html><html lang="en"><meta charset="utf-8"><link rel="stylesheet" href="' + productionCssPath
  + '"><div id="root"></div><script type="module">' + [
  'import React from "react";',
  'import { createRoot } from "react-dom/client";',
  'import { CARD_WRITING_STEP_MS } from "/src/card-writing.mjs";',
  'import { loadDemo } from "/src/demo-data";',
  'await loadDemo();',
  'const { api } = await import("/src/api");',
  'const { default: App } = await import("/src/App");',
  "const event = " + JSON.stringify(event) + ";",
  "const replyText = " + JSON.stringify(replyText) + ";",
  "const historyText = " + JSON.stringify(historyText) + ";",
  "const systemText = " + JSON.stringify(systemText) + ";",
  "const awayText = " + JSON.stringify(awayText) + ";",
  "const commandResult = " + JSON.stringify(commandResult) + ";",
  "const activityDetail = " + JSON.stringify(activityDetail) + ";",
  "const activityFixtures = " + JSON.stringify(activityFixtures) + ";",
  'const load = api.load;',
  'api.load = async (...args) => {',
  '  const history = await load(...args);',
  '  return args[0] === event.conversation ? [...history, { ...event, id: "c6c61cbb-56e9-41f8-a79a-c4f2dc586240", seq: 99990, ts: Date.now() - 10000, text: historyText }] : history;',
  '};',
  'const fixture = window.cardRevealFixture = { callback: null, frames: [], observed: [], finished: false, step: CARD_WRITING_STEP_MS, noteFrames: {}, followFrames: [], nextSeq: event.seq };',
  'api.send = async (conversation, text, to) => {',
  '  fixture.ack = { ...event, id: "eb7cfe20-9017-4dbd-ba09-a18a6ededd70", seq: ++fixture.nextSeq, conversation, text, to, sender: "human", ts: Date.now() };',
  '  return fixture.ack;',
  '};',
  'fixture.emitSystem = () => fixture.callback({ ...event, id: "78b4af9f-4bdd-4b56-9923-88b2c3db6b66", seq: ++fixture.nextSeq, kind: "system", sender: "consilium", text: systemText, ts: Date.now() });',
  'fixture.emitAway = () => fixture.callback({ ...event, id: "52a89fb9-68c1-4786-a292-363420323c2a", seq: ++fixture.nextSeq, text: awayText, ts: Date.now() });',
  'fixture.commandReceipt = () => ({ ...event, id: "d9b3c11a-bc83-4cd0-bc72-04d9fc45e959", seq: ++fixture.nextSeq, sender: "human", ts: Date.now(), text: ["Ran command from Claude\x27s message (edited by you) (exit 0, succeeded, 0.4 s):", "\x60\x60\x60text", commandResult, "\x60\x60\x60", "(command ref " + event.id + "#0)"].join("\\n") });',
  'fixture.emitCommandResult = () => fixture.callback(fixture.commandReceipt());',
  'fixture.runningKeys = []; fixture.runCount = 0;',
  'api.runningCommands = async () => [...fixture.runningKeys];',
  'api.runCommand = async (conversation, eventId, index) => {',
  '  if (conversation !== event.conversation || eventId !== event.id || index !== 0) throw Error("Unexpected command identity");',
  '  fixture.runCount++; fixture.runningKeys = [eventId + "#" + index];',
  '  return new Promise(resolve => { fixture.finishRun = () => { const receipt = fixture.commandReceipt(); fixture.runningKeys = []; fixture.callback(receipt); resolve(receipt); }; });',
  '};',
  'fixture.emitAfterCommand = () => fixture.callback({ ...event, id: "86d4f212-c454-44f4-b3c7-3e7cc9e9464f", seq: ++fixture.nextSeq, sender: "human", ts: Date.now(), text: "Review the next fixture task." });',
  'if (new URLSearchParams(location.search).has("bounds")) {',
  '  const stamp = Date.now();',
  '  api.running = async () => [event.conversation];',
  '  api.liveTurn = async conversation => ({',
  '    turn: { conversation, state: "running", agent: "gpt", agents: activityFixtures.map(({ id }) => id), round: 1, rounds: 2 },',
  '    activities: activityFixtures.map(({ id, kind, label, completed }) => ({',
  '      agent: id, kind, label, detail: activityDetail, conversation, started_at: stamp, updated_at: stamp,',
  '      progress: { completed, total: 4, current_task: "Reported task " + activityDetail },',
  '    })),',
  '  });',
  '}',
  'fixture.article = text => Array.from(document.querySelectorAll("article.msg")).find(node => node.textContent.includes(text));',
  'const getParts = node => Array.from(node.querySelectorAll(".card-writing")).map(cell => {',
  '  const overlay = cell.querySelector(".card-writing-overlay");',
  '  const text = overlay?.cloneNode(true);',
  '  text?.querySelectorAll(".card-writing-cursor").forEach(cursor => cursor.remove());',
  '  return { full: cell.querySelector(".card-writing-reserve")?.textContent, shown: text?.textContent,',
  '    code: !!cell.closest("pre"), hidden: overlay?.getAttribute("aria-hidden"), cursor: overlay?.querySelector(".card-writing-cursor")?.textContent ?? null };',
  '});',
  'fixture.watchNotes = notes => {',
  '  const observer = new MutationObserver(() => {',
  '    for (const [speaker, text] of Object.entries(notes)) {',
  '      const card = Array.from(document.querySelectorAll("[data-reveal-speaker=" + speaker + "]")).find(node => node.textContent.includes(text));',
  '      if (!card) continue;',
  '      const frames = fixture.noteFrames[speaker] ??= [];',
  '      const next = { active: card.dataset.revealActive === "true", parts: getParts(card) };',
  '      if (JSON.stringify(frames.at(-1)) !== JSON.stringify(next)) frames.push(next);',
  '    }',
  '  });',
  '  observer.observe(document.querySelector(".messages"), { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ["data-reveal-active"] });',
  '  fixture.stopNotes = () => observer.disconnect();',
  '};',
  'fixture.emit = (observe = true) => {',
  '  if (!observe) { fixture.callback({ ...event, ts: Date.now() }); return; }',
  '  let lastParts = "";',
  '  let sawArrival = false;',
  '  const list = document.querySelector(".messages");',
  '  const history = fixture.article(historyText);',
  '  fixture.followBefore = { top: list.scrollTop, height: list.scrollHeight, oldTop: history.getBoundingClientRect().top };',
  '  fixture.followRequests = [];',
  '  const ownScrollTo = Object.getOwnPropertyDescriptor(list, "scrollTo");',
  '  const nativeScrollTo = list.scrollTo;',
  '  list.scrollTo = function (...args) {',
  '    fixture.followRequests.push({ at: performance.now(), before: list.scrollTop, end: list.scrollHeight - list.clientHeight, top: args[0]?.top, behavior: args[0]?.behavior });',
  '    return Reflect.apply(nativeScrollTo, this, args);',
  '  };',
  '  let followArticle = null;',
  '  function recordFollow(source) {',
  '    const article = followArticle?.isConnected ? followArticle : (followArticle = fixture.article(replyText));',
  '    if (!article) return;',
  '    fixture.followFrames.push({ at: performance.now(), source, top: list.scrollTop, gap: list.scrollHeight - list.clientHeight - list.scrollTop, oldTop: history.getBoundingClientRect().top, waiting: article.dataset.revealWaiting === "true", active: article.dataset.revealActive === "true", historyActive: history.dataset.revealActive === "true" });',
  '  }',
  '  const followScroll = () => recordFollow("scroll");',
  '  list.addEventListener("scroll", followScroll, { passive: true });',
  '  let followFrame = 0;',
  '  function sampleFollow() {',
  '    recordFollow("frame");',
  '    followFrame = requestAnimationFrame(sampleFollow);',
  '  }',
  '  followFrame = requestAnimationFrame(sampleFollow);',
  '  function stopFollow() {',
  '    recordFollow("finish");',
  '    cancelAnimationFrame(followFrame);',
  '    list.removeEventListener("scroll", followScroll);',
  '    if (ownScrollTo) Object.defineProperty(list, "scrollTo", ownScrollTo);',
  '    else delete list.scrollTo;',
  '  }',
  '  function record(article) {',
  '    fixture.frames.push([article, ...article.querySelectorAll("[data-reveal]")].map(node => {',
  '      const aperture = node.querySelector(":scope > .reveal-decoration > .reveal-aperture");',
  '      const anchor = node.querySelector(":scope > .reveal-decoration > .reveal-anchor");',
  '      const content = node.querySelector(":scope > .reveal-content");',
  '      return { kind: node.dataset.reveal, active: node.dataset.revealActive === "true", waiting: node.dataset.revealWaiting === "true", width: node.offsetWidth, height: node.offsetHeight,',
  '        anchor: getComputedStyle(anchor).animationName, anchorDelay: getComputedStyle(anchor).animationDelay, anchorDuration: getComputedStyle(anchor).animationDuration,',
  '        aperture: getComputedStyle(aperture).animationName, apertureDelay: getComputedStyle(aperture).animationDelay,',
  '        apertureDuration: getComputedStyle(aperture).animationDuration, contentAnimation: getComputedStyle(content).animationName,',
  '        contentDelay: getComputedStyle(content).animationDelay, contentDuration: getComputedStyle(content).animationDuration };',
  '    }));',
  '  }',
  '  const observer = new MutationObserver(() => {',
  '    const article = fixture.article(replyText);',
  '    if (!article) return;',
  '    if (!fixture.frames.length) { recordFollow("mount"); record(article); }',
  '    const parts = getParts(article);',
  '    const key = JSON.stringify(parts);',
  '    if (key !== lastParts) fixture.observed.push(parts);',
  '    lastParts = key;',
  '  });',
  '  observer.observe(document.querySelector(".messages"), { subtree: true, childList: true, characterData: true });',
  '  fixture.callback({ ...event, ts: Date.now() });',
  '  function sample() {',
  '    const article = fixture.article(replyText);',
  '    if (article) {',
  '      record(article);',
  '      if (fixture.frames.at(-1).some(card => card.active || card.waiting)) sawArrival = true;',
  '      const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;',
  '      if (fixture.frames.length > 1 && (sawArrival || reduced) && fixture.frames.at(-1).every(card => !card.active && !card.waiting)) {',
  '        observer.disconnect();',
  '        stopFollow();',
  '        fixture.finished = true;',
  '        return;',
  '      }',
  '    }',
  '    requestAnimationFrame(sample);',
  '  }',
  '  requestAnimationFrame(sample);',
  '};',
  'createRoot(document.getElementById("root")).render(React.createElement(App));',
].join("\n") + "</script></html>";

const ms = value => {
  const first = value.split(",")[0].trim();
  return Number.parseFloat(first) * (first.endsWith("ms") ? 1 : 1000);
};
const geometry = frame => frame.map(({ kind, width, height }) => ({ kind, width, height }));

// Inspect exact boundary frames without depending on the host's animation frame rate.
// The live fixture below independently checks that the real React card writes and retires.
async function checkStrictNetrunnerPhases(page, system = false) {
  const cards = await page.evaluate(({ text, lineMs, boxMs, contentMs, system }) => {
    const original = system
      ? Array.from(document.querySelectorAll('[data-reveal-speaker="system"]')).find(node => node.textContent.includes(text))
      : window.cardRevealFixture.article(text);
    const probe = original.cloneNode(true);
    const wrapper = document.createElement("div");
    wrapper.className = "messages";
    wrapper.style.cssText = "position:fixed;inset:0;pointer-events:none;";
    const cards = [probe, ...probe.querySelectorAll("[data-reveal]")];
    cards.forEach(card => card.dataset.revealActive = "true");
    wrapper.append(probe);
    document.body.append(wrapper);
    try {
      probe.offsetHeight;
      const animations = document.getAnimations().filter(animation => {
        const target = animation.effect?.target;
        return target instanceof Element && wrapper.contains(target);
      });
      const offsets = [0, contentMs, contentMs + 24];
      return cards.map((card, index) => {
        const line = card.querySelector(":scope > .reveal-decoration > .reveal-anchor");
        const opposite = card.querySelector(":scope > .reveal-decoration > .reveal-anchor-opposite");
        const box = card.querySelector(":scope > .reveal-decoration > .reveal-aperture");
        const content = card.querySelector(":scope > .reveal-content");
        const clipInsets = () => {
          const height = box.getBoundingClientRect().height;
          const clip = /^inset\((.*)\)$/.exec(getComputedStyle(box).clipPath);
          if (!clip) return { top: 0, bottom: 0, visibleHeight: height };
          const values = clip[1].trim().split(/\s+/);
          const px = value => parseFloat(value) * (value.endsWith("%") ? height / 100 : 1);
          const top = px(values[0]);
          const bottom = px(values[2] ?? values[0]);
          return { top, bottom, visibleHeight: Math.max(0, height - top - bottom) };
        };
        // Sampling one millisecond beyond the exact CSS boundary avoids WebKit's fractional
        // animation-clock rounding at the last step while still checking the preceding frame.
        const samples = [0, lineMs / 2, lineMs - 1, lineMs, lineMs + boxMs / 2, contentMs - 1, contentMs + 1].map(time => {
          animations.forEach(animation => { animation.pause(); animation.currentTime = offsets[index] + time; });
          const left = line.getBoundingClientRect();
          const right = opposite.getBoundingClientRect();
          const aperture = clipInsets();
          return {
            time,
            lineWidth: left.width,
            lineHeight: left.height,
            oppositeWidth: right.width,
            oppositeHeight: right.height,
            lineGap: right.left - left.right,
            boxHeight: aperture.visibleHeight,
            clipTop: aperture.top,
            clipBottom: aperture.bottom,
            opacity: Number(getComputedStyle(content).opacity),
            visibility: getComputedStyle(content).visibility,
          };
        });
        return { kind: card.dataset.reveal, samples };
      });
    } finally { wrapper.remove(); }
  }, { text: system ? systemText : replyText, lineMs: NETRUNNER_LINE_MS, boxMs: NETRUNNER_BOX_MS, contentMs: NETRUNNER_CONTENT_START_MS, system });

  for (const { kind, samples } of cards) {
    const [initial, sweep, swept, opening, mid, preText, complete] = samples;
    assert.ok(initial.lineWidth <= 1 && sweep.lineWidth > 1 && sweep.lineWidth < swept.lineWidth,
      kind + " sweeps horizontally from zero width");
    assert.ok(samples.every(frame => Math.abs(frame.lineHeight - 2) <= 0.5), kind + " keeps the luminous rail two pixels high");
    assert.ok([initial, sweep, swept, opening].every(frame => frame.boxHeight <= 2.5),
      kind + " keeps the actual painted surface clipped throughout the sweep");
    assert.ok(mid.boxHeight > opening.boxHeight && mid.boxHeight < complete.boxHeight,
      kind + " exposes the painted surface only during the box phase");
    assert.ok(samples.slice(0, -1).every(frame => frame.opacity === 0 && frame.visibility === "hidden"),
      kind + " keeps text invisible through the entire opening sequence");
    assert.equal(preText.opacity, 0);
    assert.equal(complete.opacity, 1);
    assert.equal(complete.visibility, "visible", kind + " makes text visible after the complete opening sequence");
    if (system) {
      assert.ok(initial.oppositeWidth <= 1 && sweep.oppositeWidth > 1 && sweep.oppositeWidth < swept.oppositeWidth);
      assert.ok(samples.every(frame => Math.abs(frame.oppositeHeight - 2) <= .5), "the opposing rail is two pixels high");
      assert.ok(sweep.lineGap > 1 && Math.abs(swept.lineGap) <= 3, "both rails approach and meet in the center");
      assert.ok(Math.abs(mid.clipTop - mid.clipBottom) <= 1, "system notification expands vertically from the meeting line");
    }
  }
  return cards;
}

async function checkQuickHints(page) {
  const reply = page.locator("article.msg").filter({ hasText: replyText })
    .getByRole("button", { name: "Reply to Claude" });
  const tooltip = page.getByRole("tooltip").filter({ hasText: "Quote this message in the prompt box" });
  const describedBy = async () => (await reply.getAttribute("aria-describedby") ?? "").split(/\s+/).filter(Boolean);
  const initial = await describedBy();

  async function checkShownAndDismiss() {
    await tooltip.waitFor({ state: "visible" });
    const id = await tooltip.getAttribute("id");
    assert.ok(id && (await describedBy()).includes(id), "the Reply button points to the visible tooltip");
    await page.keyboard.press("Escape");
    await tooltip.waitFor({ state: "detached" });
    assert.deepEqual(await describedBy(), initial, "Escape removes only the tooltip description");
  }

  // Native scrolling can continue after Playwright has positioned an element for hover.
  // The real tooltip deliberately dismisses on scroll, so position the message first and
  // enter the button only after its hit-tested geometry and scroll events have settled.
  await page.mouse.move(0, 0);
  await reply.scrollIntoViewIfNeeded();
  const anchor = await reply.evaluate(button => new Promise((done, fail) => {
    const started = performance.now();
    let quietSince = started;
    let previousGeometry = "";
    const scrolled = () => { quietSince = performance.now(); };
    window.addEventListener("scroll", scrolled, true);
    function sample(now) {
      const rect = button.getBoundingClientRect();
      const point = { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
      const geometry = [rect.left, rect.top, rect.width, rect.height].join(",");
      const hittable = rect.width > 0 && rect.height > 0 && button.contains(document.elementFromPoint(point.x, point.y));
      if (geometry !== previousGeometry || !hittable) quietSince = now;
      previousGeometry = geometry;
      if (hittable && now - quietSince >= 100) {
        window.removeEventListener("scroll", scrolled, true);
        done(point);
      } else if (now - started >= 5000) {
        window.removeEventListener("scroll", scrolled, true);
        fail(new Error("The Reply button never settled in view before hover"));
      } else {
        requestAnimationFrame(sample);
      }
    }
    requestAnimationFrame(sample);
  }));
  await page.mouse.move(anchor.x, anchor.y);
  await tooltip.locator(".card-writing-overlay").waitFor({ state: "visible" });
  assert.equal(await tooltip.getAttribute("data-reveal-active"), "true", "hover reveals and types the chat hint");
  await checkShownAndDismiss();
  await page.mouse.move(0, 0);
  // Establish keyboard modality before focusing the control under test. The OS sets tab order.
  await page.keyboard.press("Tab");
  await reply.focus();
  const keyboardFocused = () => reply.evaluate(node => node === document.activeElement && node.matches(":focus-visible"));
  assert.equal(await keyboardFocused(), true, "the actual Reply button receives visible keyboard focus");
  await checkShownAndDismiss();
  assert.equal(await keyboardFocused(), true, "Escape preserves keyboard focus");
}

async function checkCompletedPowerShellPrompt(page) {
  const prompt = page.locator("article.msg").filter({ hasText: replyText });
  const details = prompt.locator("details.command-disclosure");
  const code = prompt.locator(".command-box pre code");
  await code.waitFor({ state: "visible" });
  assert.equal(await details.count(), 0, "PowerShell remains expanded before a result arrives");

  await page.evaluate(() => window.cardRevealFixture.emitCommandResult());
  await details.waitFor({ state: "attached" });
  assert.equal(await details.getAttribute("open"), null, "the PowerShell prompt collapses on its completion receipt");
  assert.match(await details.locator("summary").innerText(), /PowerShell command.*Succeeded/);
  const receipt = page.locator("article.msg").filter({ hasText: commandResult });
  await receipt.getByText(commandResult, { exact: true }).waitFor({ state: "visible" });

  await details.locator("summary").press("Enter");
  await code.waitFor({ state: "visible" });
  await page.evaluate(() => window.cardRevealFixture.emitAfterCommand());
  await receipt.locator("details.command-disclosure").waitFor({ state: "attached" });
  assert.equal(await receipt.locator("details.command-disclosure").getAttribute("open"), null,
    "PowerShell output collapses after the conversation moves on");
}

async function checkPowerShellTransfer(page, reduced) {
  const prompt = page.locator("article.msg").filter({ hasText: replyText });
  const source = prompt.locator("details.command-disclosure");
  const key = event.id + "#0";
  const transfer = page.locator(`[data-command-transfer="${key}"]`);
  await prompt.getByRole("button", { name: "Run", exact: true }).click();
  await source.waitFor({ state: "attached" });
  await transfer.waitFor({ state: "attached" });
  assert.equal(await source.getAttribute("open"), null, "an accepted prompt minimizes while its command is starting");
  assert.match(await source.locator("summary").innerText(), /PowerShell command.*Running/);
  assert.equal(await page.evaluate(() => window.cardRevealFixture.runCount), 1, "one click submits exactly one command");
  if (!reduced) await page.waitForFunction(key => document.querySelector(`[data-command-transfer="${key}"]`)?.dataset.transferActive === "true", key);
  const phase = await transfer.evaluate(node => {
    const card = node.querySelector(".powershell-transfer-card");
    const line = node.querySelector(".powershell-transfer-line");
    const anchor = card.querySelector(".reveal-anchor");
    const bounds = node.getBoundingClientRect();
    const recipient = card.getBoundingClientRect();
    return { rightAligned: Math.abs(recipient.right - bounds.right) <= 2,
      lineName: getComputedStyle(line).animationName, lineDuration: getComputedStyle(line).animationDuration,
      anchorDelay: getComputedStyle(anchor).animationDelay };
  });
  assert.equal(phase.rightAligned, true, "the recipient execution card is on the human side");
  if (!reduced) {
    assert.match(phase.lineName, /powershell-transfer-extend/);
    assert.equal(ms(phase.anchorDelay), ms(phase.lineDuration), "the horizontal transfer finishes before the recipient card starts opening");
  } else {
    assert.equal(phase.lineName, "none", "reduced motion skips the transfer rail");
  }
  await transfer.getByText(/Running · waiting for output/).waitFor({ state: "visible" });
  await page.waitForFunction(key => !document.querySelector(`[data-command-transfer="${key}"]`)?.dataset.transferActive, key);
  assert.equal(await transfer.locator("pre code").textContent(), "Write-Output 'fixture first line'\n  Write-Output 'fixture second line'", "the submitted command uses its exact source, with no simulated output");
  assert.equal(await page.locator("article.msg").filter({ hasText: commandResult }).count(), 0, "output appears only after a real receipt");
  await page.evaluate(() => window.cardRevealFixture.finishRun());
  await transfer.getByText("PowerShell · Succeeded", { exact: true }).waitFor({ state: "visible" });
  await page.waitForFunction(key => document.querySelector(`[data-command-transfer="${key}"] .powershell-transfer-expansion`).getBoundingClientRect().height <= 2, key);
  const resultCard = page.locator("article.msg").filter({ hasText: commandResult });
  await resultCard.waitFor({ state: "attached" });
  // The real terminal writer temporarily has both its layout reserve and visible prefix.
  // Check the final code after that one-shot animation has retired, not either duplicate text.
  await page.waitForFunction(text => {
    const card = window.cardRevealFixture.article(text);
    return card && !card.dataset.revealActive && !card.dataset.revealWaiting;
  }, commandResult);
  assert.equal(await resultCard.locator("pre code").textContent(), commandResult);
  assert.match(await source.locator("summary").innerText(), /PowerShell command.*Succeeded/);
  assert.equal(await page.evaluate(() => window.cardRevealFixture.runCount), 1, "the completed visual transfer never runs the command again");
  return phase;
}

async function checkGlobalHoverHint(page, reduced) {
  const title = "Inspect the selected connection before using it.";
  await page.evaluate(text => {
    const button = document.createElement("button");
    button.id = "global-hint-example";
    button.textContent = "Fixture connection";
    button.title = text;
    button.setAttribute("aria-describedby", "existing-tip");
    button.style.cssText = "position:fixed;top:90px;left:30px;z-index:11000";
    document.body.append(button);
  }, title);
  const button = page.getByRole("button", { name: "Fixture connection" });
  const tooltip = page.locator("#consilium-hover-tip");
  try {
    await button.hover();
    await tooltip.waitFor({ state: "visible" });
    assert.equal(await tooltip.evaluate(node => getComputedStyle(node).position), "fixed");
    assert.equal(await button.getAttribute("aria-describedby"), "existing-tip consilium-hover-tip");
    assert.equal(await button.getAttribute("title"), "", "the browser tooltip is suppressed while the shared one is shown");
    assert.equal(await page.getByRole("tooltip").count(), 1);
    if (reduced) {
      assert.equal(await tooltip.getAttribute("data-reveal-active"), null);
      assert.equal(await tooltip.locator(".reveal-content").textContent(), title);
    } else {
      assert.equal(await tooltip.getAttribute("data-reveal-active"), "true");
      assert.equal(await tooltip.locator(".card-writing-reserve").textContent(), title);
      assert.equal(await tooltip.locator(".card-writing-overlay").getAttribute("aria-hidden"), "true");
    }
    await page.keyboard.press("Escape");
    await tooltip.waitFor({ state: "hidden" });
    assert.equal(await button.getAttribute("title"), title);
    assert.equal(await button.getAttribute("aria-describedby"), "existing-tip");
  } finally {
    await button.evaluate(node => node.remove());
  }
}

async function checkNewHumanAndSystemNotes(page) {
  await page.evaluate(notes => window.cardRevealFixture.watchNotes(notes), { human: humanText, system: systemText });
  const composer = page.getByPlaceholder(/Message the council/);
  await composer.fill(humanText);
  await composer.press("Enter");
  await page.waitForFunction(text => window.cardRevealFixture.ack?.text === text, humanText);
  assert.equal(await composer.inputValue(), "", "the actual composer accepted and cleared the draft");
  await page.evaluate(() => window.cardRevealFixture.emitSystem());
  await page.waitForFunction(() => {
    const { human, system } = window.cardRevealFixture.noteFrames;
    return [human, system].every(frames => frames?.some(frame => frame.active) && !frames.at(-1).active);
  });
  const observed = await page.evaluate(() => window.cardRevealFixture.noteFrames);
  for (const [speaker, text] of Object.entries({ human: humanText, system: systemText })) {
    assert.ok(observed[speaker].some(frame => frame.active && frame.parts.some(part => part.full === text
      && part.shown && part.shown !== text)), speaker + " reveal includes visual typing");
  }
  const activeCount = observed.human.filter(frame => frame.active).length;
  await page.evaluate(() => {
    const fixture = window.cardRevealFixture;
    fixture.callback(fixture.ack);
    return new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
  });
  assert.equal(await page.locator('[data-reveal-speaker="human"]').filter({ hasText: humanText }).count(), 1);
  assert.equal(await page.evaluate(() => window.cardRevealFixture.noteFrames.human.filter(frame => frame.active).length),
    activeCount, "the later matching event does not restart the human reveal");
  await page.evaluate(() => window.cardRevealFixture.stopNotes());
}

async function checkSettingsLayout(page) {
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const grid = page.locator(".settings-modal .settings-grid");
  await grid.waitFor({ state: "visible" });
  // One section at a time: each name in the rail shows its own, with room to read and scroll.
  const names = page.locator(".settings-sections button");
  const layout = { count: await names.count(), minimumHeight: Infinity, footerVisible: true };
  for (let index = 0; index < layout.count; index++) {
    await names.nth(index).click();
    const shown = await grid.evaluate(node => {
      const panes = Array.from(node.querySelectorAll(":scope > .settings-pane")).filter(pane => pane.getClientRects().length);
      const bounds = node.getBoundingClientRect();
      const box = panes[0].getBoundingClientRect();
      const footer = node.parentElement.querySelector(".settings-footer").getBoundingClientRect();
      panes[0].scrollTop = panes[0].scrollHeight;
      const last = Array.from(panes[0].children).filter(child => child.getClientRects().length).at(-1).getBoundingClientRect();
      return { title: panes[0].querySelector("h3").textContent, panes: panes.length, height: box.height,
        inside: box.top >= bounds.top - 2 && box.bottom <= bounds.bottom + 2, endReached: last.bottom <= box.bottom + 2,
        footerVisible: footer.bottom <= window.innerHeight && footer.top >= bounds.bottom - 1 };
    });
    assert.equal(shown.panes, 1, "one settings section is shown at a time");
    assert.equal(shown.title, await names.nth(index).textContent(), "the rail shows the section it names");
    assert.equal(shown.inside, true, shown.title + " stays inside Settings");
    assert.equal(shown.endReached, true, "the end of " + shown.title + " is reached by its scrollbar");
    layout.minimumHeight = Math.min(layout.minimumHeight, shown.height);
    layout.footerVisible &&= shown.footerVisible;
  }
  assert.ok(layout.count >= 8, "all eight settings sections are in the rail");
  assert.ok(layout.minimumHeight >= 180, "every section has enough room for its own scrollable controls");
  assert.equal(layout.footerVisible, true, "Settings Done stays reachable outside the grid");
  await page.getByRole("button", { name: "Done", exact: true }).click();
  return layout;
}

async function checkAwayArrival(page) {
  const messages = page.locator(".messages");
  const before = await messages.evaluate(node => node.scrollTop);
  assert.ok(before > 100, "the fixture has enough transcript history to scroll away");
  await messages.hover();
  await page.mouse.wheel(0, -before - 200);
  await page.waitForFunction(() => document.querySelector(".messages").scrollTop < 5);
  // A trackpad gesture on WebKit may still have momentum when it first crosses the top
  // threshold. Measure the settled reader position, not a transient frame of that gesture.
  const settledTop = () => messages.evaluate(node => new Promise(done => {
    let previous = node.scrollTop;
    let quietSince = performance.now();
    const sample = now => {
      const top = node.scrollTop;
      if (Math.abs(top - previous) > .5) quietSince = now;
      previous = top;
      if (now - quietSince >= 120) done(top);
      else requestAnimationFrame(sample);
    };
    requestAnimationFrame(sample);
  }));
  const pinned = await settledTop();
  await page.getByRole("button", { name: "Jump to the newest message" }).waitFor({ state: "visible" });
  await page.evaluate(() => window.cardRevealFixture.emitAway());
  const arrival = page.locator("article.msg").filter({ hasText: awayText });
  await arrival.waitFor({ state: "attached" });
  await page.waitForFunction(text => {
    const card = window.cardRevealFixture.article(text);
    return card?.dataset.revealActive || card?.dataset.revealWaiting;
  }, awayText);
  await page.waitForFunction(text => {
    const card = window.cardRevealFixture.article(text);
    return card && !card.dataset.revealActive && !card.dataset.revealWaiting;
  }, awayText);
  const after = await settledTop();
  assert.ok(Math.abs(after - pinned) <= 4, `an arrival does not move a manually unpinned transcript (pinned ${pinned}, after ${after})`);
  return { pinned, after };
}

async function checkExplainabilityBounds(page) {
  await page.waitForFunction(({ detail, count }) => {
    const tasks = Array.from(document.querySelectorAll(".main.has-wallpaper .thinking-slot.has-workers .activity-task"));
    return tasks.length === count && tasks.every(task => task.textContent.endsWith(detail))
      && document.querySelectorAll(".activity-percent").length === count;
  }, { detail: activityDetail, count: activityFixtures.length });
  const explainability = await page.evaluate(expected => {
    const region = document.querySelector(".thinking-text");
    function paint(row, color) {
      const sample = document.createElement("span");
      sample.hidden = true;
      sample.style.color = color;
      row.appendChild(sample);
      const computed = getComputedStyle(sample).color;
      sample.remove();
      return computed;
    }
    const rows = Array.from(region.querySelectorAll(".activity-line"), (row, index) => {
      const agent = row.querySelector(".activity-agent");
      const task = row.querySelector(".activity-task");
      const entry = expected[index];
      const range = document.createRange();
      range.selectNodeContents(task.querySelector(".typed"));
      const visual = row.cloneNode(true);
      visual.querySelectorAll(".visually-hidden").forEach(node => node.remove());
      const accessible = row.querySelector(":scope > .visually-hidden");
      return {
        text: Array.from(visual.children, child => child.textContent).join(" "),
        accessible: accessible?.textContent,
        logRole: region.querySelector(".activity-lines")?.getAttribute("role"),
        accessibleClipped: accessible?.getBoundingClientRect().width <= 1 && accessible?.getBoundingClientRect().height <= 1,
        agent: agent.textContent,
        task: task.textContent,
        taskLines: new Set(Array.from(range.getClientRects(), rect => rect.top)).size,
        agentColor: getComputedStyle(agent).color,
        taskColor: getComputedStyle(task.querySelector(".typed") ?? task).color,
        expectedAgentColor: paint(row, "var(--c-" + entry.id + ")"),
        expectedTaskColor: paint(row, "color-mix(in srgb, " + entry.color + " 55%, var(--text))"),
      };
    });
    const title = region.closest(".thinking")?.querySelector(".thinking-title")?.getAttribute("title") ?? "";
    return { rows, title, text: rows.map(row => row.text).join("\n"), chips: region.querySelectorAll(".activity-chip").length };
  }, activityFixtures);
  assert.equal(explainability.chips, 0, "Explainability uses text rows without pills");
  assert.equal(explainability.rows.length, activityFixtures.length);
  for (const [index, { name, label, completed }] of activityFixtures.entries()) {
    const row = explainability.rows[index];
    assert.equal(row.agent, name);
    assert.equal(row.task, "Reported task " + activityDetail);
    assert.equal(row.taskLines, 1, "long task text stays on one visual line");
    assert.equal(row.text, name + " · " + row.task + " " + (completed * 100 / 4) + "%");
    assert.equal(row.accessible, name + " · " + row.task);
    assert.ok(explainability.title.includes(name + " · " + row.task + " · " + (completed * 100 / 4) + "%"),
      "full status and percentage remain in the Explainability hover summary");
    assert.equal(row.logRole, "log", "activity rows live in an accessible log");
    assert.equal(row.accessibleClipped, true, "assistive status text does not duplicate the visual row");
    assert.equal(explainability.text.split(name).length - 1, 1, "each AI name occurs once");
    assert.equal(explainability.text.split(label).length - 1, 0, "a reported plan task replaces the activity label");
    assert.equal(row.agentColor, row.expectedAgentColor, "name uses its AI identity color");
    assert.equal(row.taskColor, row.expectedTaskColor, "description uses its activity color");
    assert.notEqual(row.agentColor, row.taskColor, "identity and activity remain visibly distinct");
  }
  assert.equal(explainability.text.split(activityDetail).length - 1, activityFixtures.length);
  const bounds = await page.evaluate(() => {
    const main = document.querySelector(".main").getBoundingClientRect();
    const slot = document.querySelector(".thinking-slot");
    const { paddingLeft, paddingRight } = getComputedStyle(slot);
    const card = document.querySelector(".thinking");
    const nodes = Array.from(document.querySelectorAll(".thinking-slot, .thinking, .thinking-text, .activity-lines, .activity-line, .activity-percent"));
    const boxes = nodes.map(node => {
      const { left, right } = node.getBoundingClientRect();
      return { name: node.className, left, right, scroll: node.scrollWidth - node.clientWidth };
    });
    return {
      left: main.left, right: Math.min(main.right, window.innerWidth), boxes,
      availableWidth: slot.clientWidth - parseFloat(paddingLeft) - parseFloat(paddingRight),
      cardWidth: card.getBoundingClientRect().width,
      progress: Array.from(document.querySelectorAll(".activity-percent"), row => row.textContent),
    };
  });
  assert.deepEqual(bounds.progress, ["25%", "75%", "50%"], "percentages remain visible beside the shortened tasks");
  assert.ok(Math.abs(bounds.cardWidth - bounds.availableWidth) < 2, "Explainability fills the chat width");
  for (const box of bounds.boxes) {
    assert.ok(box.left >= bounds.left - 1 && box.right <= bounds.right + 1 && box.scroll <= 1,
      box.name + " stays inside .main " + JSON.stringify({ box, left: bounds.left, right: bounds.right }));
  }
  const liveRows = await checkCurrentExplainabilityRows(page);
  return { ...bounds, rows: explainability.rows, liveRows };
}

async function checkCurrentExplainabilityRows(page) {
  const updated = "Compile the current change";
  const agents = [...activityFixtures.map(({ id }) => id), "grok", "deepseek"];
  await page.evaluate(({ conversation, agents, updated }) => {
    const fixture = window.cardRevealFixture;
    fixture.turnCallback({ conversation, state: "running", agent: "gpt", agents, round: 1, rounds: 2 });
    const stamp = Date.now() + 1000;
    for (const id of ["gpt", "grok", "deepseek"]) {
      fixture.activityCallback({ conversation, agent: id, kind: "running", label: id === "gpt" ? updated : "Running current checks", detail: "", started_at: stamp, updated_at: stamp });
    }
  }, { conversation, agents, updated });
  await page.waitForFunction(({ count, updated }) => {
    const rows = Array.from(document.querySelectorAll(".activity-line"));
    return document.querySelector(".thinking-count")?.textContent?.includes(count + " working")
      && rows.some(row => row.querySelector(".activity-agent")?.textContent === "ChatGPT"
        && row.querySelector(".activity-task")?.textContent === updated);
  }, { count: agents.length, updated });
  const live = await page.evaluate(updatedText => {
    const lines = document.querySelector(".activity-lines");
    const rows = Array.from(lines.querySelectorAll(".activity-line"));
    const gptRow = rows.find(row => row.querySelector(".activity-agent")?.textContent === "ChatGPT"
      && row.querySelector(".activity-task")?.textContent === updatedText);
    const title = document.querySelector(".thinking-title")?.getAttribute("title") ?? "";
    const countText = document.querySelector(".thinking-count")?.textContent ?? "";
    const linesRect = lines.getBoundingClientRect();
    const visibleRows = rows.slice(-3);
    return {
      gptTask: gptRow?.querySelector(".activity-task")?.textContent,
      gptStatus: gptRow?.querySelector(".visually-hidden")?.textContent,
      gptPast: gptRow?.classList.contains("past") ?? true,
      count: rows.length,
      countText,
      title,
      overflow: getComputedStyle(lines).overflowY,
      visibleFit: visibleRows.length === 3 && visibleRows.every(row => {
        const rect = row.getBoundingClientRect();
        return rect.top >= linesRect.top - 1 && rect.bottom <= linesRect.bottom + 1;
      }),
    };
  }, updated);
  assert.equal(live.gptTask, updated);
  assert.equal(live.gptStatus, "ChatGPT · " + updated);
  assert.equal(live.gptPast, false, "the updated worker row is active");
  assert.equal(live.count, 4, "the rolling feed retains at most one hidden exiting row above the three shown");
  assert.equal(live.overflow, "hidden", "the three-line feed clips scrolled-out rows");
  assert.equal(live.visibleFit, true, "the newest three activity rows fit without clipping");
  assert.equal(live.countText, `${agents.length} working · round 1 of 2`);
  // Default demo agents define gpt/claude/gemini; senderName falls back to raw id for grok/deepseek.
  for (const label of ["ChatGPT", "Claude", "Gemini", "grok", "deepseek"]) {
    assert.ok(live.title.includes(label), `Explainability hover summary includes active worker ${label}`);
  }
  await page.evaluate(conversation => {
    const stamp = Date.now() + 2000;
    window.cardRevealFixture.activityCallback({ conversation, agent: "claude", kind: "completed", label: "Finished", detail: "", started_at: stamp, updated_at: stamp });
  }, conversation);
  await page.waitForFunction(count => document.querySelector(".thinking-count")?.textContent?.includes(count + " working"), agents.length - 1);
  const afterComplete = await page.evaluate(() => document.querySelector(".thinking-title")?.getAttribute("title") ?? "");
  assert.equal(afterComplete.includes("Claude"), false, "a completed worker leaves the active Explainability summary");
  await page.evaluate(conversation => window.cardRevealFixture.turnCallback({ conversation, state: "idle", agent: null, agents: [], round: 1, rounds: 2 }), conversation);
  await page.locator(".activity-lines").waitFor({ state: "detached" });
  return { ...live, completedRowRemoved: true, idlePanelRemoved: true };
}

async function runCase(origin, theme, reduced, width = 1240) {
  const name = [theme, reduced ? "reduced" : "normal", width].join("-");
  const context = await browser.newContext({
    reducedMotion: reduced ? "reduce" : "no-preference",
    viewport: { width, height: 900 },
    serviceWorkers: "block",
  });
  try {
    if (theme === "netrunner") {
      // Exercise Windows PowerShell UI on both hosted WebKit platforms as well as Chromium.
      await context.addInitScript(() => {
        Object.defineProperty(navigator, "platform", { get: () => "Win32" });
        Object.defineProperty(navigator, "userAgent", { get: () => "Fixture Windows NT 10.0" });
      });
    }
    await context.route("**/*", route => {
      const url = route.request().url();
      return url.startsWith(origin + "/") || /^(data|blob|about):/.test(url) ? route.continue() : route.abort();
    });
    const page = await context.newPage();
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    const boundsCase = theme === "netrunner" && !reduced;
    await page.goto(origin + fixturePath + "?theme=" + theme + "&step=5" + (boundsCase ? "&wallpaper=1&bounds=1" : ""));
    await page.waitForFunction(text => !!window.cardRevealFixture?.callback && !!window.cardRevealFixture.article(text), historyText);
    assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), theme);
    assert.equal(await page.evaluate(text => {
      const old = window.cardRevealFixture.article(text);
      return old.dataset.revealActive === "true" || !!old.querySelector("[data-reveal-active=true], .card-writing");
    }, historyText), false, "loaded history remains static");

    // The initial history load performs its own scroll and deferred layout. A new-arrival
    // regression must start from a settled, following transcript rather than race startup.
    await page.evaluate(() => new Promise((done, fail) => {
      const list = document.querySelector(".messages");
      const started = performance.now();
      let previousTop = NaN;
      let previousHeight = NaN;
      let quietSince = started;
      const sample = now => {
        const top = list.scrollTop;
        const height = list.scrollHeight;
        const atEnd = height - top - list.clientHeight <= 4;
        if (!atEnd || Math.abs(top - previousTop) > .5 || height !== previousHeight) quietSince = now;
        previousTop = top;
        previousHeight = height;
        if (atEnd && now - quietSince >= 120) done();
        else if (now - started >= 5000) fail(new Error(`The initial transcript did not settle at its bottom (top ${top}, height ${height}, client ${list.clientHeight}, gap ${height - top - list.clientHeight}, waiting ${list.querySelectorAll('[data-reveal-waiting="true"]').length})`));
        else requestAnimationFrame(sample);
      };
      requestAnimationFrame(sample);
    }));

    await page.evaluate(() => window.cardRevealFixture.emit());
    await page.waitForFunction(() => window.cardRevealFixture.finished, null, { timeout: 20000 });
    const { frames, observed, step } = await page.evaluate(() => ({
      frames: window.cardRevealFixture.frames,
      observed: window.cardRevealFixture.observed,
      step: window.cardRevealFixture.step,
    }));
    assert.ok(frames.length > 1, "recorded the live browser throughout reveal");
    const initial = frames[0];
    const final = frames.at(-1);
    assert.deepEqual(initial.map(card => card.kind), ["message", "command", "module"]);
    for (const frame of frames) assert.deepEqual(geometry(frame), geometry(initial), "card geometry stays fixed");
    assert.ok(final.every(card => !card.active), "the one-shot reveal retires");
    if (reduced) {
      assert.ok(frames.every(frame => frame.every(card => !card.active && card.anchor === "none" && card.aperture === "none")),
        "reduced motion never starts an opening animation");
    } else {
      const active = frames.find(frame => frame.every(card => card.active));
      assert.ok(active, "new parent and nested surfaces get a reveal");
      const [parent, child] = active;
      assert.match(parent.anchor, /card-anchor-extend/);
      const duration = { netrunner: NETRUNNER_BOX_MS, retro84: 220, glass: 260 }[theme];
      assert.ok(active.every(card => Math.abs(ms(card.apertureDuration) - duration) <= 1),
        "the parent and nested boxes use the theme's expansion duration");
      if (theme === "netrunner") {
        for (const card of active) {
          assert.equal(card.aperture, "netrunner-box-open");
          assert.equal(ms(card.anchorDuration), NETRUNNER_LINE_MS);
          assert.equal(ms(card.apertureDelay) - ms(card.anchorDelay), NETRUNNER_LINE_MS);
          assert.equal(card.contentAnimation, "netrunner-content-ready");
          assert.equal(ms(card.contentDelay), ms(card.anchorDelay));
          assert.equal(ms(card.contentDuration), NETRUNNER_CONTENT_START_MS);
        }
        assert.equal(ms(child.anchorDelay), NETRUNNER_CONTENT_START_MS, "nested command begins after the parent box opens");
        assert.equal(ms(active[2].anchorDelay), NETRUNNER_CONTENT_START_MS + 24, "the module starts after the parent box and its ordered offset");
      } else {
        assert.ok(Math.abs(ms(child.anchorDelay) - ms(parent.apertureDelay) - 90) <= 2, "child starts 90 ms after the parent aperture");
      }
    }

    const typing = !reduced && theme !== "glass";
    if (typing) {
      assert.equal(step, 31);
      for (const code of [false, true]) {
        const parts = observed.flat().filter(part => part.code === code);
        assert.ok(parts.some(part => part.shown && part.shown !== part.full), "visual text passes through a partial prefix");
        assert.ok(parts.every(part => part.hidden === "true"), "the animated overlay always stays hidden from assistive technologies");
        for (const full of new Set(parts.map(part => part.full))) {
          const matching = parts.filter(part => part.full === full);
          const prefixes = new Set(matching.map(part => part.shown).filter(Boolean));
          assert.ok(prefixes.size <= 18, "typing stays within the capped frame count per text");
          assert.ok([...prefixes].every(prefix => full.startsWith(prefix)), "visual frames preserve the text prefix");
        }
        if (theme === "netrunner") {
          assert.ok(parts.some(part => part.shown && part.shown !== part.full && part.cursor === "█"), "Netrunner shows the block cursor while typing");
          // A prose line's cursor can rest after its last character while the shared writing head
          // moves through a newline. Independent code writers remove the cursor as soon as done.
          if (code) assert.ok(parts.filter(part => part.shown === part.full).every(part => part.cursor === null), "completed code removes its cursor");
        }
      }
      assert.ok(observed.flat().some(part => part.code && /\n {2}Write-Output/.test(part.full)), "layout reserve keeps complete multiline PowerShell");
      const finalText = await page.evaluate(text => {
        const article = window.cardRevealFixture.article(text);
        return { reply: article.textContent, command: article.querySelector(".command-box pre code")?.textContent };
      }, replyText);
      assert.ok(finalText.reply.includes(replyText), "the complete reply is visible once the reveal retires");
      assert.equal(finalText.command, "Write-Output 'fixture first line'\n  Write-Output 'fixture second line'");
      assert.equal(await page.locator(".card-writing-cursor").count(), 0, "no typing cursor remains after the reveal");
    } else {
      assert.ok(observed.every(parts => parts.length === 0), "Glass and reduced motion show static text");
    }

    await page.evaluate(() => {
      window.cardRevealFixture.emit(false);
      return new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
    });
    const repeated = await page.evaluate(text => {
      const matching = Array.from(document.querySelectorAll("article.msg")).filter(node => node.textContent.includes(text));
      return { count: matching.length, active: matching[0]?.dataset.revealActive === "true" };
    }, replyText);
    assert.deepEqual(repeated, { count: 1, active: false }, "duplicate live receipt does not replay the reveal");
    const strictPhases = boundsCase ? await checkStrictNetrunnerPhases(page) : null;
    const follow = await page.evaluate(() => ({ before: window.cardRevealFixture.followBefore, frames: window.cardRevealFixture.followFrames, requests: window.cardRevealFixture.followRequests }));
    if (!reduced) {
      const firstActive = follow.frames.find(frame => frame.active);
      assert.ok(follow.frames.some(frame => frame.waiting), "a fresh card reserves its geometry before playing the entrance");
      assert.ok(firstActive && firstActive.gap <= 5, `the entrance begins only after the following transcript reaches its final position (first active gap: ${firstActive?.gap})`);
      assert.ok(follow.frames.every(frame => !frame.historyActive), "following the new card never restarts an older card");
      if (firstActive.top > follow.before.top + 20) {
        const waiting = follow.frames.filter(frame => frame.waiting);
        const trajectory = waiting.filter((frame, index) => !index || frame.top !== waiting[index - 1].top)
          .map(({ source, top, gap, oldTop, at }) => ({ source, top, gap, oldTop, at: Math.round(at) }));
        const diagnostics = JSON.stringify({ before: follow.before, firstActive, requests: follow.requests.slice(0, 16), trajectory: trajectory.slice(0, 24) });
        assert.ok(follow.requests.some(request => request.top > request.before + 1 && request.top < request.end - 1), `following requests an intermediate scroll position: ${diagnostics}`);
        assert.ok(follow.frames.some(frame => frame.waiting && frame.top > follow.before.top + 1 && frame.top < firstActive.top - 1),
          `old messages glide upward while the new card waits: ${diagnostics}`);
      }
    }
    const powerShellTransfer = theme === "netrunner" && (width === 1920 || reduced) ? await checkPowerShellTransfer(page, reduced) : null;
    const quickHints = theme === "glass" && !reduced;
    if (quickHints) await checkQuickHints(page);
    if (theme === "glass") await checkGlobalHoverHint(page, reduced);
    const freshHumanAndSystem = boundsCase && width === 1920;
    if (freshHumanAndSystem) await checkNewHumanAndSystemNotes(page);
    const systemPhases = freshHumanAndSystem ? await checkStrictNetrunnerPhases(page, true) : null;
    const explainabilityBounds = boundsCase ? await checkExplainabilityBounds(page) : null;
    if (quickHints) await checkCompletedPowerShellPrompt(page);
    const awayArrival = boundsCase && width === 1920 ? await checkAwayArrival(page) : null;
    const settingsLayout = boundsCase ? [await checkSettingsLayout(page)] : null;
    if (settingsLayout && width === 1920) {
      await page.setViewportSize({ width: 960, height: 680 });
      settingsLayout.push(await checkSettingsLayout(page));
      await page.setViewportSize({ width, height: 900 });
    }
    assert.deepEqual(errors, [], "no unhandled JavaScript errors");
    return { name, geometry: geometry(initial), frames: frames.length, typing, strictPhases, systemPhases, quickHints, freshHumanAndSystem, explainabilityBounds, settingsLayout, awayArrival, powerShellTransfer };
  } finally {
    await context.close();
  }
}

try {
  if (modulePath && !isAbsolute(modulePath)) throw Error("CONSILIUM_PLAYWRIGHT_MODULE must be an absolute module path.");
  const { webkit } = modulePath ? await import(pathToFileURL(modulePath).href) : await import("playwright");
  const { build, createServer } = await import(pathToFileURL(join(root, "node_modules/vite/dist/node/index.js")).href);
  cachePrefix = join(await realpath(tmpdir()), "consilium-card-webkit-");
  cache = await mkdtemp(cachePrefix);
  const config = { root, configFile: join(root, "vite.config.ts"), configLoader: "native", cacheDir: cache, logLevel: "error" };
  const bundles = await build({ ...config, build: { write: false } });
  const assets = [bundles].flat().flatMap(bundle => bundle.output).filter(file => file.type === "asset");
  const html = assets.find(file => file.fileName === "index.html");
  assert.ok(html, "the production build emitted its entry HTML");
  const stylesheets = [...String(html.source).matchAll(/<link\b[^>]*rel="stylesheet"[^>]*href="\/?([^"]+\.css)"/g)];
  assert.ok(stylesheets.length, "the production HTML references a compiled stylesheet");
  const productionCss = stylesheets.map(([, name]) => {
    const stylesheet = assets.find(file => file.fileName === name);
    assert.ok(stylesheet, "the production build emitted " + name);
    return String(stylesheet.source);
  }).join("\n");
  server = await createServer({
    ...config,
    server: { host: "127.0.0.1", port: 0, watch: null, ws: false },
    plugins: [{
      name: "card-reveal-webkit-fixture",
      enforce: "pre",
      transform(source, id) {
        if (!id.replaceAll("\\", "/").endsWith("/src/api.ts")) return;
        const subscriptions = [
          ["export function onEvent(fn: (e: ChatEvent) => void): Promise<UnlistenFn> {", "callback"],
          ["export function onActivity(fn: (activity: AgentActivity) => void): Promise<UnlistenFn> {", "activityCallback"],
          ["export function onTurn(fn: (t: TurnState) => void): Promise<UnlistenFn> {", "turnCallback"],
        ];
        for (const [signature, key] of subscriptions) {
          assert.ok(source.includes(signature), "the app exposes the actual " + key + " subscription");
          source = source.replace(signature, signature
            + "\n  const fixture = (window as any).cardRevealFixture;"
            + "\n  if (fixture) {"
            + "\n    const listeners = fixture." + key + "Listeners ??= new Set();"
            + "\n    listeners.add(fn);"
            + "\n    fixture." + key + " = (payload: any) => { for (const listener of [...listeners]) listener(payload); };"
            + "\n    return Promise.resolve(() => { listeners.delete(fn); if (!listeners.size) fixture." + key + " = null; });"
            + "\n  }\n");
        }
        return source;
      },
      configureServer(vite) {
        vite.middlewares.use(async (request, response, next) => {
          const pathname = request.url?.split("?")[0];
          if (pathname === productionCssPath) {
            response.setHeader("Content-Type", "text/css");
            response.end(productionCss);
            return;
          }
          if (pathname !== fixturePath) return next();
          try {
            response.setHeader("Content-Type", "text/html");
            response.end(await vite.transformIndexHtml(request.url, fixture));
          } catch (error) { next(error); }
        });
      },
    }],
  });
  await server.listen();
  const origin = "http://127.0.0.1:" + server.httpServer.address().port;
  browser = await webkit.launch({ headless: true });
  const cases = ["glass", "netrunner", "retro84"].flatMap(theme => [[theme, false, theme === "netrunner" ? 1920 : 1240], [theme, true]]);
  cases.push(["netrunner", false, 650]);
  for (const [theme, reduced, width] of cases) {
    try {
      const result = await runCase(origin, theme, reduced, width);
      results.push({ ...result, passed: true });
      console.log("PASS " + result.name);
    } catch (error) {
      const name = [theme, reduced ? "reduced" : "normal", width ?? 1240].join("-");
      results.push({ name, passed: false, error: error.stack });
      console.error("FAIL " + name + " " + error.message);
    }
  }
} catch (error) {
  results.push({ name: "WebKit setup", passed: false, error: error.stack });
  console.error(error.stack);
} finally {
  await browser?.close();
  await server?.close();
  if (cache?.startsWith(cachePrefix)) await rm(cache, { recursive: true, force: true });
  const passed = results.length > 0 && results.every(result => result.passed);
  if (report) {
    await mkdir(dirname(resolve(report)), { recursive: true });
    await writeFile(report, JSON.stringify({ browser: "webkit", platform: process.platform, passed, results }, null, 2) + "\n");
  }
  if (!passed) process.exitCode = 1;
}
