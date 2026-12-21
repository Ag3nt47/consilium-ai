/** A separate spoken representation of chat leaves the full Markdown and command cards intact. */
export const DEFAULT_PHONETICS = {
  C2BMC: "C two B M C", CUDA: "coo duh", PySide6: "Pie side six",
  Qwen: "Quen", API: "A P I", git: "git",
};

function replaceJson(text) {
  // Scan balanced JSON including nested values and quoted braces. This also catches an inline
  // raw object, while keeping ordinary prose in square brackets and Markdown link labels.
  let cursor = 0;
  let output = "";
  for (let index = 0; index < text.length; index++) {
    if (text[index] !== "{" && text[index] !== "[") continue;
    const stack = [text[index]];
    let quoted = false;
    let escaped = false;
    let end = index + 1;
    for (; end < text.length && stack.length; end++) {
      const character = text[end];
      if (quoted) {
        if (escaped) escaped = false;
        else if (character === "\\") escaped = true;
        else if (character === '"') quoted = false;
      } else if (character === '"') quoted = true;
      else if (character === "{" || character === "[") stack.push(character);
      else if (character === "}" || character === "]") {
        if ((character === "}" ? "{" : "[") !== stack.pop()) break;
      }
    }
    if (stack.length) { index = end - 1; continue; }
    const value = text.slice(index, end);
    try {
      JSON.parse(value);
      output += text.slice(cursor, index) + " I included structured details in chat. ";
      cursor = end;
      index = end - 1;
    } catch { /* Keep ordinary bracketed prose unchanged. */ }
  }
  return output + text.slice(cursor);
}

export function sanitizeForSpeech(text, phonetics = DEFAULT_PHONETICS) {
  const withoutCode = text
    .replace(/(\x60{3,}|~{3,})[\s\S]*?(?:\1|$)/g,
      "\nI included the code in chat.\n")
    .replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, "");
  let spoken = replaceJson(withoutCode)
    .replace(/^[ \t]*(?:Traceback \(most recent call last\):|at\s+\S+\s*\(|File\s+["'].*["'], line\s+\d+|Caused by:).*$/gm, "")
    .replace(/^[ \t]*(?:PS [A-Za-z]:\\[^\n]+)$/gm, "")
    .replace(/^[ \t]{4,}\S.*$/gm, "")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/https?:\/\/[^\s)>]+/gi, "a link")
    .replace(/(["'])(?:[A-Za-z]:[\\/]|\\\\|\/)[^\r\n]+?\1/g, "a file path")
    .replace(/(?:\b[A-Za-z]:[\\/]|\\\\)[^\s<>"]+/g, "a file path")
    .replace(/(?:\/[\w.+-]+){3,}(?:\/[\w.+-]+)*/g, "a file path")
    .replace(/^\s*(?:#{1,6}\s+|[-*+•]\s+|\d+[.)]\s+|>\s*)/gm, "")
    .replace(/(?:\*\*|__|~~|\x60)/g, "")
    .replace(/[|*_~]/g, " ")
    .replace(/\s+/g, " ").trim();
  // Replace whole words in one pass so expanding an acronym cannot trigger another replacement.
  const terms = Object.keys(phonetics).filter(Boolean).sort((a, b) => b.length - a.length);
  if (terms.length) {
    const rules = new Map(terms.map((term) => [term.toLowerCase(), phonetics[term]]));
    const escaped = terms.map((term) => term.replace(/[.*+?^$\x7b\x7d()|[\]\\]/g, "\\$&"));
    spoken = spoken.replace(new RegExp("\\b(?:" + escaped.join("|") + ")\\b", "gi"),
      (token) => rules.get(token.toLowerCase()) ?? token);
  }
  return spoken;
}

export function speechPriority(event) {
  if (event.kind === "error" || event.requests?.length ||
      /^(?:URGENT|CRITICAL|BLOCKED|REQUEST)\s*:/im.test(event.text)) return 10;
  if (event.kind === "message" && /\b(?:failed|blocked|needs approval|action required)\b/i.test(event.text)) return 5;
  return 1;
}

export function isNoise(text) {
  return !text || /^(?:(?:i\s+)?(?:agree|acknowledge|understood|okay|ok|thanks|thank you|noted|pass|no update|no further comments)[.!]?\s*)$/i.test(text);
}

export function limitBriefing(text) {
  // This is a hard bound even when the local model ignores its requested word budget.
  const sentences = text.trim().split(/(?<=[.!?])\s+/);
  const short = sentences.slice(0, 2).join(" ").trim();
  const words = short.split(/\s+/).filter(Boolean);
  if (words.length <= 25) return short;
  return sentences[0].split(/\s+/).slice(0, 20).join(" ").replace(/[,.!?:;-]+$/, "") + ". Details are in chat.";
}

export function fallbackBriefing(messages) {
  const meaningful = [...new Set(messages.filter((text) => !isNoise(text)))];
  if (!meaningful.length) return "";
  if (meaningful.length === 1) return limitBriefing(meaningful[0]);
  const firstSentences = meaningful.slice(0, 3).map((text) => {
    const first = text.match(/^.*?[.!?](?=\s|$)/)?.[0] ?? text;
    return first.split(/\s+/).slice(0, 8).join(" ").replace(/[.!?,;:]+$/, "");
  });
  return limitBriefing(firstSentences.join(", and ") + ".");
}
