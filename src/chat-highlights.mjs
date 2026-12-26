// Pure parsing and color-resolution helpers for chat @mentions and TASK:/Tasks: status highlights.

/** Default `:root` hex fallbacks for built-in participant CSS variables. */
const DEFAULT_PARTICIPANT_COLORS = {
  human: "#f1eadb",
  gpt: "#6fd6b4",
  claude: "#e9a36b",
  gemini: "#7aa7ff",
  grok: "#c4c9d4",
  deepseek: "#6b8cff",
  llama: "#b07cff",
};

/** Known participant aliases that resolve even before an agent catalogue loads. */
const BUILTIN_PARTICIPANTS = [
  { id: "human", names: ["human"] },
  { id: "gpt", names: ["gpt", "chatgpt"] },
  { id: "claude", names: ["claude"] },
  { id: "gemini", names: ["gemini"] },
  { id: "grok", names: ["grok"] },
  { id: "deepseek", names: ["deepseek"] },
  { id: "llama", names: ["llama"] },
  { id: "qwen", names: ["qwen"] },
  { id: "deepseekr18b", names: ["deepseekr18b", "deepseek-r1-8b"] },
];

const BROADCAST_IDS = new Set(["all", "everyone", "consilium"]);

const CUSTOM_PALETTE = [
  "#38bdf8",
  "#34d399",
  "#f472b6",
  "#a78bfa",
  "#fb923c",
  "#2dd4bf",
  "#facc15",
  "#fb7185",
];

/**
 * Deterministic fallback color for custom AIs that don't have a built-in `--c-<id>` CSS variable.
 * @param {string} id
 * @returns {string}
 */
function fallbackColor(id) {
  let hash = 0;
  for (let i = 0; i < id.length; i += 1) {
    hash = (hash * 31 + id.charCodeAt(i)) >>> 0;
  }
  return CUSTOM_PALETTE[hash % CUSTOM_PALETTE.length];
}

/**
 * Builds the ordered list of participant matchers from built-ins and runtime `agents`.
 * @param {readonly { id: string; name: string }[]} agents
 * @returns {{ id: string; aliases: string[] }[]}
 */
function participantMatchers(agents = []) {
  const byId = new Map();
  for (const entry of BUILTIN_PARTICIPANTS) {
    byId.set(entry.id, new Set(entry.names));
  }
  for (const agent of agents) {
    const id = agent.id.toLowerCase();
    const aliases = byId.get(id) ?? new Set([id]);
    aliases.add(id);
    if (agent.name) aliases.add(agent.name.toLowerCase());
    byId.set(id, aliases);
  }
  return Array.from(byId, ([id, aliases]) => ({
    id,
    aliases: Array.from(aliases).sort((a, b) => b.length - a.length),
  }));
}

/**
 * Resolves a raw `@token` (without `@`) to a participant `{ id, computer }`, matching backend rules:
 * exact participant names first (supporting hyphenated IDs), then `<participant>-<computer>`.
 * @param {string} rawToken
 * @param {readonly { id: string; name: string }[]} agents
 * @returns {{ id: string; computer: string | null } | null}
 */
export function resolveMention(rawToken, agents = []) {
  const token = rawToken.toLowerCase().replace(/-+$/, "");
  if (!token) return null;

  const matchers = participantMatchers(agents);
  for (const matcher of matchers) {
    if (matcher.aliases.includes(token)) {
      return { id: matcher.id, computer: null };
    }
  }
  if (BROADCAST_IDS.has(token)) {
    return { id: token === "everyone" ? "all" : token, computer: null };
  }

  let bestMatch = null;
  for (const matcher of matchers) {
    for (const alias of matcher.aliases) {
      if (token.startsWith(`${alias}-`)) {
        const rest = token.slice(alias.length + 1);
        if (rest && (!bestMatch || alias.length > bestMatch.aliasLength)) {
          bestMatch = { id: matcher.id, computer: rest, aliasLength: alias.length };
        }
      }
    }
  }
  for (const broadcast of ["all", "everyone"]) {
    if (token.startsWith(`${broadcast}-`)) {
      const rest = token.slice(broadcast.length + 1);
      if (rest && (!bestMatch || broadcast.length > bestMatch.aliasLength)) {
        bestMatch = { id: "all", computer: rest, aliasLength: broadcast.length };
      }
    }
  }
  return bestMatch ? { id: bestMatch.id, computer: bestMatch.computer } : null;
}

/**
 * CSS color expression for a participant id (including remote `<id>-<computer>` handles).
 * Always emits a `var(--c-<id>, <fallback>)` expression so unknown or overridden themes stay colored.
 * @param {string} idOrHandle
 * @param {readonly { id: string; name: string }[]} agents
 * @returns {string}
 */
export function participantColor(idOrHandle, agents = []) {
  const normalized = (resolveMention(idOrHandle, agents)?.id ?? idOrHandle).toLowerCase();
  if (BROADCAST_IDS.has(normalized)) return "var(--accent)";
  const fallback = DEFAULT_PARTICIPANT_COLORS[normalized] ?? fallbackColor(normalized);
  return `var(--c-${normalized}, ${fallback})`;
}

/**
 * Resolves a human/AI display name (including `"Claude (MSI-AGENT47)"` or `"The human"`) to a CSS color.
 * @param {string} displayName
 * @param {readonly { id: string; name: string }[]} agents
 * @returns {string | null}
 */
export function resolveActorColor(displayName, agents = []) {
  const trimmed = displayName.trim();
  if (!trimmed) return null;
  if (/^the human$/i.test(trimmed) || /^you(?:\s+\(.+\))?$/i.test(trimmed)) {
    return participantColor("human", agents);
  }
  const baseName = trimmed.replace(/\s+\([^)]+\)$/, "").trim().toLowerCase();
  const match = participantMatchers(agents).find((m) => m.aliases.includes(baseName));
  return match ? participantColor(match.id, agents) : null;
}

/**
 * Splits a single line into plain text, `inline code`, and resolved `@mention` tokens.
 * Inline code spans are preserved verbatim without mention highlighting inside backticks.
 * @param {string} text
 * @param {readonly { id: string; name: string }[]} agents
 * @returns {({ type: "text"; text: string } | { type: "code"; text: string } | { type: "mention"; text: string; id: string; computer: string | null; color: string })[]}
 */
export function tokenizeInline(text, agents = []) {
  const out = [];
  const pushText = (chunk) => {
    if (!chunk) return;
    const prev = out[out.length - 1];
    if (prev && prev.type === "text") prev.text += chunk;
    else out.push({ type: "text", text: chunk });
  };

  for (const part of text.split(/(`[^`\n]+`)/g)) {
    if (part.length > 2 && part.startsWith("`") && part.endsWith("`")) {
      out.push({ type: "code", text: part.slice(1, -1) });
      continue;
    }

    let cursor = 0;
    for (let i = 0; i < part.length; i += 1) {
      if (part[i] !== "@") continue;
      if (i > 0 && !/[\s,(\[{"']/.test(part[i - 1])) continue;
      const tail = part.slice(i + 1);
      const match = /^([a-z0-9_-]+)/i.exec(tail);
      if (!match) continue;
      const rawToken = match[1].replace(/[-_]+$/, "");
      if (!rawToken) continue;
      const nextChar = tail[rawToken.length] ?? "";
      const afterNext = tail[rawToken.length + 1] ?? "";
      if (nextChar === "/" || (nextChar === "." && /\w/.test(afterNext))) continue;
      const resolved = resolveMention(rawToken, agents);
      if (!resolved) continue;

      pushText(part.slice(cursor, i));
      out.push({
        type: "mention",
        text: `@${rawToken}`,
        id: resolved.id,
        computer: resolved.computer,
        color: participantColor(resolved.id, agents),
      });
      cursor = i + 1 + rawToken.length;
      i = cursor - 1;
    }
    pushText(part.slice(cursor));
  }
  return out;
}

/**
 * `tokenizeInline`, with **bold** understood: its asterisks are dropped and its tokens marked
 * `bold`. `at` is where a token starts in `text`, for showing a line while it is being typed.
 * Asterisks that are not a pair around words (`2**8`, a lone `**`) stay as they were written.
 * @param {string} text
 * @param {readonly { id: string; name: string }[]} agents
 */
export function tokenizeStyled(text, agents = []) {
  const out = [];
  const push = (from, to, bold) => {
    let at = from;
    for (const token of tokenizeInline(text.slice(from, to), agents)) {
      out.push({ ...token, bold, at });
      at += token.text.length + (token.type === "code" ? 2 : 0);
    }
  };
  // Asterisks inside `code` are code.
  const seen = text.replace(/`[^`\n]+`/g, (code) => "x".repeat(code.length));
  let cursor = 0;
  for (const pair of seen.matchAll(/(?<![\w*])\*\*(?=[^\s*])(.*?[^\s*])\*\*(?![\w*])/g)) {
    push(cursor, pair.index, false);
    cursor = pair.index + pair[0].length;
    push(pair.index + 2, cursor - 2, true);
  }
  push(cursor, text.length, false);
  return out;
}

// Kept in exact parity with the backend TASK parser in src-tauri/src/tasks.rs:565-596.
const TASK_VERBS = [
  { kind: "take", badge: "TAKING", verbs: ["take", "taking", "took", "claim", "start", "starting", "doing"] },
  { kind: "hand", badge: "HANDOFF", verbs: ["hand", "handoff", "give"] },
  { kind: "done", badge: "COMPLETED", verbs: ["done", "did", "finished", "finish", "complete", "completed"] },
  { kind: "blocked", badge: "BLOCKED", verbs: ["block", "blocked"] },
  { kind: "add", badge: "ADDED", verbs: ["add", "todo", "new"] },
  { kind: "priority", badge: "PRIORITY", verbs: ["priority"] },
  { kind: "reopen", badge: "REOPENED", verbs: ["reopen", "undo"] },
  { kind: "drop", badge: "DROPPED", verbs: ["drop", "remove", "cancel"] },
  { kind: "merge", badge: "MERGE", verbs: ["merge"] },
];

/**
 * Parses an AI or human `TASK: <verb> <arg>` line outside fenced code blocks.
 * @param {string} line
 * @returns {{ kind: string; badge: string; verb: string; arg: string } | null}
 */
export function parseTaskLine(line) {
  const m = /^\s*TASK:\s*(.+)$/i.exec(line);
  if (!m) return null;
  const rest = m[1].trim();
  const split = /^(\S+)\s+([\s\S]+)$/.exec(rest);
  if (!split) return null;
  const [, verb, arg] = split;
  const cleanVerb = verb.toLowerCase().replace(/:+$/, "");
  const cleanArg = arg.trim();
  if (!cleanArg) return null;

  const matched = TASK_VERBS.find((entry) => entry.verbs.includes(cleanVerb));
  if (!matched) return null;
  if (matched.kind === "merge" && !/^#\d+\s* into \s*#\d+$/.test(cleanArg)) return null;
  return { kind: matched.kind, badge: matched.badge, verb, arg: cleanArg };
}

const DIRECTIVE_LINES = [
  { kind: "withdraw", label: "WITHDRAW:", prefix: "WITHDRAW:" },
  { kind: "remember", label: "REMEMBER:", prefix: "REMEMBER:" },
  { kind: "title", label: "TITLE:", prefix: "TITLE:" },
];

/**
 * Parses a non-REQUEST protocol directive line (`WITHDRAW:`, `REMEMBER:`, `TITLE:`) outside fenced blocks.
 * @param {string} line
 * @returns {{ kind: "withdraw" | "remember" | "title"; label: string; arg: string } | null}
 */
export function parseDirectiveLine(line) {
  const trimmed = line.trimStart();
  const upper = trimmed.toUpperCase();
  for (const entry of DIRECTIVE_LINES) {
    if (upper.startsWith(entry.prefix)) {
      const arg = trimmed.slice(entry.prefix.length).trim();
      if (!arg) return null;
      return { kind: entry.kind, label: entry.label, arg };
    }
  }
  return null;
}

const NOTE_CLAUSE_VERBS = [
  { prefix: "took ", kind: "take", badge: "TAKING" },
  { prefix: "handed ", kind: "hand", badge: "HANDOFF" },
  { prefix: "finished ", kind: "done", badge: "COMPLETED" },
  { prefix: "is blocked on ", kind: "blocked", badge: "BLOCKED" },
  { prefix: "added ", kind: "add", badge: "ADDED" },
  { prefix: "set ", kind: "priority", badge: "PRIORITY" },
  { prefix: "reopened ", kind: "reopen", badge: "REOPENED" },
  { prefix: "removed ", kind: "drop", badge: "DROPPED" },
  { prefix: "merged duplicate ", kind: "merge", badge: "MERGED" },
];

function matchNoteClauseVerb(text) {
  const lower = text.toLowerCase();
  return NOTE_CLAUSE_VERBS.find((entry) => lower.startsWith(entry.prefix)) ?? null;
}

function parseProgress(raw) {
  if (!raw) return null;
  if (/^the task list is empty\.?$/i.test(raw)) {
    return { raw, parts: [{ kind: "neutral", text: raw }] };
  }
  const body = raw.replace(/^Progress:\s*/i, "").replace(/\.$/, "");
  const segments = body.split(/,\s*/).map((part) => {
    if (/\bdone\b/i.test(part)) return { kind: "done", text: part };
    if (/\bin progress\b/i.test(part)) return { kind: "take", text: part };
    if (/\bblocked\b/i.test(part)) return { kind: "blocked", text: part };
    return { kind: "neutral", text: part };
  });
  return { raw, parts: segments };
}

/**
 * Parses a Consilium `Tasks: ...` system note into structured actor, action clauses, and progress.
 * @param {string} text
 * @param {readonly { id: string; name: string }[]} agents
 * @returns {{
 *   actor: { name: string; color: string | null } | null;
 *   clauses: { kind: string; badge: string; text: string; target?: { name: string; color: string | null } }[];
 *   progress: { raw: string; parts: { kind: string; text: string }[] } | null;
 * } | null}
 */
export function parseTasksNote(text, agents = []) {
  if (!text.startsWith("Tasks: ")) return null;
  let body = text.slice("Tasks: ".length).trim();
  let progressRaw = null;
  const progressMatch = /^(.*?)(?:\s+)(Progress:\s*.+|The task list is empty\.)$/.exec(body);
  if (progressMatch) {
    body = progressMatch[1].trim();
    progressRaw = progressMatch[2].trim();
  }
  const progress = parseProgress(progressRaw);
  const bodyNoDot = body.replace(/\.$/, "");

  if (/^the shared board was updated on /i.test(bodyNoDot)) {
    return {
      actor: null,
      clauses: [{ kind: "sync", badge: "SYNCED", text: body }],
      progress,
    };
  }

  const stagedMatch = /^(The human)\s+(staged \d+ unassigned tasks?)\.?$/i.exec(bodyNoDot);
  if (stagedMatch) {
    return {
      actor: { name: stagedMatch[1], color: participantColor("human", agents) },
      clauses: [{ kind: "add", badge: "STAGED", text: stagedMatch[2] }],
      progress,
    };
  }

  let firstHit = null;
  const lowerBody = bodyNoDot.toLowerCase();
  for (const entry of NOTE_CLAUSE_VERBS) {
    const marker = ` ${entry.prefix}`;
    const idx = lowerBody.indexOf(marker);
    if (idx > 0 && (!firstHit || idx < firstHit.idx)) {
      firstHit = { idx, entry };
    }
  }
  if (!firstHit) {
    return {
      actor: null,
      clauses: [{ kind: "sync", badge: "TASKS", text: body }],
      progress,
    };
  }

  const actorName = bodyNoDot.slice(0, firstHit.idx).trim();
  const rest = bodyNoDot.slice(firstHit.idx + 1).trim();
  const rawSegments = rest.split("; ");
  const merged = [];
  for (const seg of rawSegments) {
    if (merged.length === 0 || matchNoteClauseVerb(seg)) {
      merged.push(seg);
    } else {
      merged[merged.length - 1] = `${merged[merged.length - 1]}; ${seg}`;
    }
  }

  const clauses = merged.map((seg) => {
    const matched = matchNoteClauseVerb(seg);
    const kind = matched?.kind ?? "sync";
    const badge = matched?.badge ?? "TASKS";
    if (kind === "hand") {
      const toIdx = seg.toLowerCase().lastIndexOf(" to ");
      if (toIdx > 0) {
        const targetName = seg.slice(toIdx + 4).trim();
        const targetColor = resolveActorColor(targetName, agents);
        if (targetColor) {
          return {
            kind,
            badge,
            text: seg.slice(0, toIdx + 4),
            target: { name: targetName, color: targetColor },
          };
        }
      }
    }
    return { kind, badge, text: seg };
  });

  return {
    actor: { name: actorName, color: resolveActorColor(actorName, agents) },
    clauses,
    progress,
  };
}

/**
 * Extracts explicit or natural language task ownership claims from an AI's message.
 * Remote handles (e.g. `@claude-lukes-mbp`) do not create local task claims.
 * @param {string} text
 * @param {string} defaultAgent
 * @param {readonly { id: string; name: string }[]} agents
 * @returns {{ agent: string; action: string; task: string }[]}
 */
export function extractTaskClaims(text, defaultAgent, agents = []) {
  if (defaultAgent === "human") return [];
  const claims = [];
  const seen = new Set();

  // Check multi-agent breakdown lines: e.g. "- **@claude:** <task>" or "@claude will handle <task>"
  for (const line of text.split("\n")) {
    const multiMatch = /^\s*(?:[-*]\s+)?(?:\*\*)?@([a-z0-9_-]+)(?:\*\*)?:?(?:\*\*)?\s*(.+)$/i.exec(line);
    if (multiMatch) {
      const resolved = resolveMention(multiMatch[1], agents);
      const targetAgent =
        resolved && resolved.computer === null
          ? agents.find((a) => a.id.toLowerCase() === resolved.id)
          : undefined;
      const desc = multiMatch[2].replace(/\*\*/g, "").trim();
      const assignsWork = /^(?:please\s+)?(?:take|taking|handle|own|implement|build|fix|review|work|proceed|connect|add|create|prepare|continue|finish|stage|commit|inspect|audit|monitor|capture|update|test)\b/i.test(desc);
      if (targetAgent && assignsWork) {
        const short = desc.slice(0, 160);
        const key = `${targetAgent.id}:${short}`;
        if (!seen.has(key)) {
          seen.add(key);
          claims.push({
            agent: targetAgent.id,
            action: targetAgent.id === defaultAgent ? "is taking" : "was assigned",
            task: short,
          });
        }
      }
    }
  }

  // Check explicit author claim
  const explicit = /^\s*(?:TAKING|OWNING|WORKING ON|CLAIM_TASK):\s*(.+)$/im.exec(text)?.[1];
  if (explicit) {
    const desc = explicit.trim().slice(0, 160);
    const key = `${defaultAgent}:${desc}`;
    if (!seen.has(key)) {
      seen.add(key);
      claims.push({ agent: defaultAgent, action: "claimed", task: desc });
    }
  }

  // Natural language claim from author
  const natural = /\bI(?:'ll|’ll| will| am|'m|’m)\s+(?:take|handle|own|implement|build|fix|review|work on)\s+([^.!?\n]{3,160})/i.exec(text)?.[1];
  if (natural) {
    const desc = natural.trim();
    const key = `${defaultAgent}:${desc}`;
    if (!seen.has(key)) {
      seen.add(key);
      claims.push({ agent: defaultAgent, action: "is taking", task: desc });
    }
  }

  return claims;
}
