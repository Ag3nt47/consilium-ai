import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  extractTaskClaims,
  parseDirectiveLine,
  parseTaskLine,
  parseTasksNote,
  participantColor,
  resolveActorColor,
  resolveMention,
  tokenizeInline,
  tokenizeStyled,
} from "../src/chat-highlights.mjs";

const customAgents = [
  { id: "gpt", name: "ChatGPT" },
  { id: "claude", name: "Claude" },
  { id: "gemini", name: "Gemini" },
  { id: "mistral", name: "Mistral" },
  { id: "mistral-large", name: "Mistral Large" },
  { id: "qwen", name: "Qwen" },
];

test("resolveMention handles built-in AIs, @human, @all, remote handles, and longest-alias overlap", () => {
  assert.deepEqual(resolveMention("human", customAgents), { id: "human", computer: null });
  assert.deepEqual(resolveMention("claude", customAgents), { id: "claude", computer: null });
  assert.deepEqual(resolveMention("ChatGPT", customAgents), { id: "gpt", computer: null });
  assert.deepEqual(resolveMention("everyone", customAgents), { id: "all", computer: null });

  assert.deepEqual(resolveMention("claude-msi-agent47", customAgents), {
    id: "claude",
    computer: "msi-agent47",
  });
  assert.deepEqual(resolveMention("human-lukes-mbp", customAgents), {
    id: "human",
    computer: "lukes-mbp",
  });
  assert.deepEqual(resolveMention("all-msi-agent47", customAgents), {
    id: "all",
    computer: "msi-agent47",
  });

  // Longest-alias match wins over shorter prefix participant IDs
  assert.deepEqual(resolveMention("deepseek-r1-8b-msi-agent47", customAgents), {
    id: "deepseekr18b",
    computer: "msi-agent47",
  });
  assert.deepEqual(resolveMention("mistral", customAgents), {
    id: "mistral",
    computer: null,
  });
  assert.deepEqual(resolveMention("mistral-mac", customAgents), {
    id: "mistral",
    computer: "mac",
  });
  assert.deepEqual(resolveMention("mistral-large", customAgents), {
    id: "mistral-large",
    computer: null,
  });
  assert.deepEqual(resolveMention("mistral-large-mac", customAgents), {
    id: "mistral-large",
    computer: "mac",
  });

  assert.equal(resolveMention("tauri-apps", customAgents), null);
  assert.equal(resolveMention("example", customAgents), null);
});

test("tokenizeInline highlights mentions outside code spans and ignores emails, package scopes, or unknown handles", () => {
  const tokens = tokenizeInline(
    "Ask @human, (@claude), ,@claude, @claude:, @claude-msi-agent47, @qwen, @all, and @claude. Skip `@gpt`, a@b.com, user.name@claude.com, build+@claude.com, ops_@claude.com, @gpt/tools, @types/react, @claude/pkg, @claude.com, and @unknown.", // consilium-allow-secret-scan (synthetic email boundary test)
    customAgents,
  );

  const mentions = tokens.filter((t) => t.type === "mention");
  assert.deepEqual(
    mentions.map((m) => ({ text: m.text, id: m.id, computer: m.computer, color: m.color })),
    [
      { text: "@human", id: "human", computer: null, color: "var(--c-human, #f1eadb)" },
      { text: "@claude", id: "claude", computer: null, color: "var(--c-claude, #e9a36b)" },
      { text: "@claude", id: "claude", computer: null, color: "var(--c-claude, #e9a36b)" },
      { text: "@claude", id: "claude", computer: null, color: "var(--c-claude, #e9a36b)" },
      { text: "@claude-msi-agent47", id: "claude", computer: "msi-agent47", color: "var(--c-claude, #e9a36b)" },
      { text: "@qwen", id: "qwen", computer: null, color: participantColor("qwen", customAgents) },
      { text: "@all", id: "all", computer: null, color: "var(--accent)" },
      { text: "@claude", id: "claude", computer: null, color: "var(--c-claude, #e9a36b)" },
    ],
  );

  const code = tokens.filter((t) => t.type === "code");
  assert.deepEqual(code, [{ type: "code", text: "@gpt" }]);

  const plain = tokens
    .filter((t) => t.type === "text")
    .map((t) => t.text)
    .join("");
  assert.match(plain, /a@b\.com/); // consilium-allow-secret-scan (synthetic email boundary test)
  assert.match(plain, /user\.name@claude\.com/); // consilium-allow-secret-scan (synthetic email boundary test)
  assert.match(plain, /build\+@claude\.com/); // consilium-allow-secret-scan (synthetic email boundary test)
  assert.match(plain, /ops_@claude\.com/); // consilium-allow-secret-scan (synthetic email boundary test)
  assert.match(plain, /@gpt\/tools/);
  assert.match(plain, /@types\/react/);
  assert.match(plain, /@claude\/pkg/);
  assert.match(plain, /@claude\.com/);
  assert.match(plain, /@unknown\./);
});

test("participantColor always emits a fallback for CSS variables", () => {
  for (const id of ["human", "gpt", "claude", "gemini", "grok", "deepseek", "llama", "qwen"]) {
    assert.match(participantColor(id, customAgents), new RegExp(`^var\\(--c-${id}, #[0-9a-f]{6}\\)$`));
  }
  assert.equal(participantColor("all", customAgents), "var(--accent)");
});

test("extractTaskClaims ignores remote handles and keeps local participant claims", () => {
  assert.deepEqual(extractTaskClaims("@claude-lukes-mbp: take Fix PR #396", "gpt", customAgents), []);
  assert.deepEqual(extractTaskClaims("- **@claude:** take Fix PR #396", "gpt", customAgents), [
    { agent: "claude", action: "was assigned", task: "take Fix PR #396" },
  ]);
  assert.deepEqual(extractTaskClaims("@ChatGPT: fix deadline test", "gpt", customAgents), [
    { agent: "gpt", action: "is taking", task: "fix deadline test" },
  ]);
});

test("parseDirectiveLine classifies WITHDRAW, REMEMBER, and TITLE lines", () => {
  assert.deepEqual(parseDirectiveLine("WITHDRAW: all"), {
    kind: "withdraw",
    label: "WITHDRAW:",
    arg: "all",
  });
  assert.deepEqual(parseDirectiveLine("  remember: @claude owns CI checks"), {
    kind: "remember",
    label: "REMEMBER:",
    arg: "@claude owns CI checks",
  });
  assert.deepEqual(parseDirectiveLine("TITLE: Chat color codes"), {
    kind: "title",
    label: "TITLE:",
    arg: "Chat color codes",
  });
  assert.equal(parseDirectiveLine("WITHDRAW:   "), null);
  assert.equal(parseDirectiveLine("REQUEST: approve build"), null);
});

test("parseTaskLine classifies task taking, handoff, completion, blockers, and other actions", () => {
  assert.deepEqual(parseTaskLine("TASK: take #1 Review PR #387"), {
    kind: "take",
    badge: "TAKING",
    verb: "take",
    arg: "#1 Review PR #387",
  });
  assert.deepEqual(parseTaskLine("  task: hand #2 to @claude-msi-agent47"), {
    kind: "hand",
    badge: "HANDOFF",
    verb: "hand",
    arg: "#2 to @claude-msi-agent47",
  });
  assert.deepEqual(parseTaskLine("TASK: done #3"), {
    kind: "done",
    badge: "COMPLETED",
    verb: "done",
    arg: "#3",
  });
  assert.deepEqual(parseTaskLine("TASK: blocked #4 - waiting on CI"), {
    kind: "blocked",
    badge: "BLOCKED",
    verb: "blocked",
    arg: "#4 - waiting on CI",
  });
  assert.deepEqual(parseTaskLine("TASK: add Write tests"), {
    kind: "add",
    badge: "ADDED",
    verb: "add",
    arg: "Write tests",
  });
  assert.deepEqual(parseTaskLine("TASK: priority #4 high"), {
    kind: "priority",
    badge: "PRIORITY",
    verb: "priority",
    arg: "#4 high",
  });
  assert.deepEqual(parseTaskLine("TASK: reopen #3"), {
    kind: "reopen",
    badge: "REOPENED",
    verb: "reopen",
    arg: "#3",
  });
  assert.deepEqual(parseTaskLine("TASK: drop #5"), {
    kind: "drop",
    badge: "DROPPED",
    verb: "drop",
    arg: "#5",
  });

  assert.deepEqual(parseTaskLine("TASK: merge #5 into #1"), {
    kind: "merge", badge: "MERGE", verb: "merge", arg: "#5 into #1",
  });
  assert.equal(parseTaskLine("TASK: merge #5"), null);
  assert.equal(parseTaskLine("TASK: assign #1 to @claude"), null);
  assert.equal(parseTaskLine("TASK: unknown #1"), null);
  assert.equal(parseTaskLine("TASK: take   "), null);
  assert.equal(parseTaskLine("Not a task line"), null);
});

test("parseTasksNote parses multi-clause board notes, handoffs, staged plans, syncs, and progress", () => {
  const multi = parseTasksNote(
    "Tasks: Claude (MSI-AGENT47) took #1 Fix login; handed #2 Review docs to Gemini; is blocked on #3 Deploy (needs token); finished #4 Cleanup. Progress: 1 of 4 done (25%), 2 in progress, 1 blocked.",
    customAgents,
  );
  assert.ok(multi);
  assert.deepEqual(multi.actor, { name: "Claude (MSI-AGENT47)", color: "var(--c-claude, #e9a36b)" });
  assert.deepEqual(multi.clauses, [
    { kind: "take", badge: "TAKING", text: "took #1 Fix login" },
    {
      kind: "hand",
      badge: "HANDOFF",
      text: "handed #2 Review docs to ",
      target: { name: "Gemini", color: "var(--c-gemini, #7aa7ff)" },
    },
    { kind: "blocked", badge: "BLOCKED", text: "is blocked on #3 Deploy (needs token)" },
    { kind: "done", badge: "COMPLETED", text: "finished #4 Cleanup" },
  ]);
  assert.deepEqual(multi.progress, {
    raw: "Progress: 1 of 4 done (25%), 2 in progress, 1 blocked.",
    parts: [
      { kind: "done", text: "1 of 4 done (25%)" },
      { kind: "take", text: "2 in progress" },
      { kind: "blocked", text: "1 blocked" },
    ],
  });

  // Semicolon inside a task title stays attached to its clause rather than breaking parsing
  const semi = parseTasksNote("Tasks: Gemini took #1 Fix a; b bug. Progress: 0 of 1 done (0%), 1 in progress.", customAgents);
  assert.ok(semi);
  assert.equal(semi.clauses.length, 1);
  assert.equal(semi.clauses[0].text, "took #1 Fix a; b bug");

  const staged = parseTasksNote("Tasks: The human staged 3 unassigned tasks. Progress: 0 of 3 done (0%).", customAgents);
  assert.ok(staged);
  assert.deepEqual(staged.actor, { name: "The human", color: "var(--c-human, #f1eadb)" });
  assert.deepEqual(staged.clauses, [{ kind: "add", badge: "STAGED", text: "staged 3 unassigned tasks" }]);

  const synced = parseTasksNote("Tasks: the shared board was updated on MSI-AGENT47. The task list is empty.", customAgents);
  assert.ok(synced);
  assert.equal(synced.actor, null);
  assert.deepEqual(synced.clauses, [{ kind: "sync", badge: "SYNCED", text: "the shared board was updated on MSI-AGENT47." }]);
  assert.deepEqual(synced.progress?.parts, [{ kind: "neutral", text: "The task list is empty." }]);
});

test("resolveActorColor maps display names and ignores unknown strings", () => {
  assert.equal(resolveActorColor("The human", customAgents), "var(--c-human, #f1eadb)");
  assert.equal(resolveActorColor("ChatGPT (Lukes-MBP)", customAgents), "var(--c-gpt, #6fd6b4)");
  assert.equal(resolveActorColor("Unknown Actor", customAgents), null);
});

test("styles.css defines mention, directive, and amber blocked semantic colors, and MessageBody guards fenced blocks", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  for (const token of [
    "--task-take:",
    "--task-hand:",
    "--task-done:",
    "--task-blocked: #f59e0b;",
    "--task-priority: #f472b6;",
    "--directive-withdraw:",
    "--directive-remember:",
    "--directive-title:",
    ".mention {",
    ".directive-line {",
    ".task-line {",
    ".task-clause {",
    ".note-tasks {",
  ]) {
    assert.ok(css.includes(token), `Expected CSS to define ${token}`);
  }
  assert.doesNotMatch(css, /--task-blocked:\s*#ff6b6b/i);

  const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  const bodyIdx = app.indexOf("function MessageBody(");
  const noteIdx = app.indexOf("function NoteBody(", bodyIdx);
  assert.ok(bodyIdx >= 0 && noteIdx > bodyIdx);
  const bodySlice = app.slice(bodyIdx, noteIdx);
  const fenceStartIdx = bodySlice.indexOf("if (fi !== undefined) {");
  const materialIdx = bodySlice.indexOf("isMaterialLanguage(fence.lang)", fenceStartIdx);
  const commandIdx = bodySlice.indexOf("<CommandBox", fenceStartIdx);
  const fenceCheckIdx = bodySlice.indexOf("if (inside.has(i)) return null;");
  const taskIdx = bodySlice.indexOf("parseTaskLine(line)");
  const directiveIdx = bodySlice.indexOf("parseDirectiveLine(line)");
  const inlineIdx = bodySlice.indexOf("<Inline text={line}");
  assert.ok(
    fenceStartIdx > 0 &&
      materialIdx > fenceStartIdx &&
      commandIdx > materialIdx &&
      fenceCheckIdx > commandIdx &&
      taskIdx > fenceCheckIdx &&
      directiveIdx > fenceCheckIdx &&
      inlineIdx > fenceCheckIdx,
  );
});

test("bold is drawn as bold, around names, numbers and code too, and never eats other asterisks", () => {
  const agents = [{ id: "gpt", name: "ChatGPT" }, { id: "claude", name: "Claude" }];
  const drawn = (text) => tokenizeStyled(text, agents).map((token) => `${token.bold ? "B" : "-"}${token.type}:${token.text}`);
  assert.deepEqual(drawn("**@gpt:** please check **#698:** first"), ["Bmention:@gpt", "Btext::", "-text: please check ", "Btext:#698:", "-text: first"]);
  assert.deepEqual(drawn("- **Luke:** run `npm **test**` and **`x`**"), ["-text:- ", "Btext:Luke:", "-text: run ", "-code:npm **test**", "-text: and ", "Bcode:x"]);
  for (const plain of ["2**8 is 256", "a ** b ** c", "**not closed", "x**y**z", "****", "/src/**/*.ts and **"]) {
    assert.deepEqual(drawn(plain), [`-text:${plain}`]);
  }
  // Each token knows where it starts, so a line being typed shows neither too much nor too little.
  const text = "a **bold @claude** `c` end";
  for (const token of tokenizeStyled(text, agents)) {
    assert.equal(text.slice(token.at + (token.type === "code" ? 1 : 0)).startsWith(token.text), true, token.text);
  }
});
