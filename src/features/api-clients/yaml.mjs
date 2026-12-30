// The part of YAML that API descriptions are written in, read into plain values. Anchors, tags,
// merge keys and several documents in one file are refused by name: a guess would call the wrong
// thing.

const NUMBER = /^[-+]?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][-+]?\d+)?$/;

function scalar(text, at) {
  if (/^[&*!]/.test(text) && !/^\*\//.test(text)) throw fault(at, "it uses an anchor, an alias or a tag, which is not supported");
  if (/^[@`]/.test(text)) throw fault(at, `it cannot start with ${text[0]}`);
  if (text === "" || text === "~" || /^null$/i.test(text)) return null;
  if (/^true$/i.test(text)) return true;
  if (/^false$/i.test(text)) return false;
  return NUMBER.test(text) ? Number(text) : text;
}
const fault = (line, why) => new Error(`Line ${line + 1}: ${why}.`);

/** Reads one flow value, such as a quoted text or [a, b], from `text` at `from`. */
function flow(text, from, line, inside = false) {
  let at = from;
  const space = () => { while (/\s/.test(text[at] ?? "")) at += 1; };
  space();
  const first = text[at];
  if (first === '"') {
    let end = at + 1;
    while (end < text.length && text[end] !== '"') end += text[end] === "\\" ? 2 : 1;
    if (end >= text.length) throw fault(line, "a quotation is not closed");
    const raw = text.slice(at + 1, end).replace(/\\x([0-9a-fA-F]{2})/g, "\\u00$1").replace(/\\0/g, "\\u0000").replace(/\\ /g, " ").replace(/\t/g, "\\t").replace(/\n/g, "\\n");
    try { return [JSON.parse(`"${raw}"`), end + 1]; } catch { throw fault(line, "a quotation has an escape that is not supported"); }
  }
  if (first === "'") {
    let out = "", end = at + 1;
    for (;;) {
      if (end >= text.length) throw fault(line, "a quotation is not closed");
      if (text[end] === "'") { if (text[end + 1] !== "'") break; end += 1; }
      out += text[end]; end += 1;
    }
    return [out, end + 1];
  }
  if (first === "[" || first === "{") {
    const list = first === "[", close = list ? "]" : "}", out = list ? [] : {};
    at += 1;
    for (;;) {
      space();
      if (text[at] === close) return [out, at + 1];
      if (at >= text.length) throw fault(line, `a ${first} is not closed`);
      let [value, next] = flow(text, at, line, true);
      at = next; space();
      if (list) out.push(value);
      else {
        const key = String(value);
        value = null;
        if (text[at] === ":") { [value, at] = flow(text, at + 1, line, true); space(); }
        put(out, key, value, line);
      }
      if (text[at] === ",") at += 1;
      else if (text[at] !== close && at < text.length) throw fault(line, `there is something other than a comma inside ${first}${close}`);
    }
  }
  if (/^\?\s/.test(text.slice(at))) throw fault(line, "it has a key marked with a question mark, which is not supported");
  let end = at;
  while (end < text.length && !(inside ? /[,\]}]/.test(text[end]) || (text[end] === ":" && /[\s,\]}]|$/.test(text[end + 1] ?? "")) : false)) end += 1;
  return [scalar(text.slice(at, end).trim(), line), end];
}

function put(into, key, value, line) {
  if (key === "<<") throw fault(line, "it merges another part in, which is not supported");
  if (Object.hasOwn(into, key)) throw fault(line, `${key} is there twice`);
  // An own property, also for a name such as __proto__.
  Object.defineProperty(into, key, { value, enumerable: true, configurable: true, writable: true });
}

/** `text` without a comment at its end, leaving quoted # alone. */
function bare(text) {
  let quote = "";
  for (let at = 0; at < text.length; at += 1) {
    const c = text[at];
    if (quote) { if (c === "\\" && quote === '"') at += 1; else if (c === quote) quote = ""; continue; }
    if ((c === '"' || c === "'") && /^$|[\s[{,:]/.test(text[at - 1] ?? "")) quote = c;
    else if (c === "#" && (at === 0 || /\s/.test(text[at - 1]))) return text.slice(0, at).trimEnd();
  }
  return text.trimEnd();
}

/** Where the key of `key: value` ends, or -1. */
function colon(text) {
  if (text[0] === '"' || text[0] === "'") {
    let end = 1;
    while (end < text.length && text[end] !== text[0]) end += text[end] === "\\" && text[0] === '"' ? 2 : 1;
    return /^\s*:(\s|$)/.test(text.slice(end + 1)) ? text.indexOf(":", end) : -1;
  }
  if (/^[[{]/.test(text)) return -1;
  const found = /:(\s|$)/.exec(text);
  return found ? found.index : -1;
}

/** @param {string} source */
export function readYaml(source) {
  const raw = source.replace(/^\uFEFF/, "").split(/\r\n|\n|\r/);
  let at = 0, depth = 0;
  const indent = (line) => line.length - line.trimStart().length;
  const skip = () => {
    while (at < raw.length && (bare(raw[at]) === "" || (at === 0 && /^%/.test(raw[at])))) at += 1;
    if (at < raw.length && /^\s*\t/.test(raw[at])) throw fault(at, "it is indented with a tab");
  };
  const block = (header, parent, line) => {
    const found = /^([|>])([-+]?)([1-9]?)([-+]?)$/.exec(header);
    if (!found) throw fault(line, "this kind of text block is not supported");
    const chomp = found[2] || found[4], lines = [];
    let inner = found[3] ? parent + Number(found[3]) : -1;
    for (; at < raw.length; at += 1) {
      const text = raw[at];
      if (text.trim() === "") { lines.push(inner >= 0 ? text.slice(inner) : ""); continue; }
      if (inner < 0) inner = indent(text);
      if (inner <= parent || indent(text) < inner) break;
      lines.push(text.slice(inner));
    }
    let kept = lines.length;
    while (kept > 0 && lines[kept - 1].trim() === "") kept -= 1;
    const body = lines.slice(0, kept);
    let out = body.join("\n");
    if (found[1] === ">") {
      out = body.reduce((all, line, n) => {
        if (n === 0) return line;
        if (line === "") return all + "\n";
        const before = body.slice(0, n).findLast((other) => other !== "") ?? "";
        // Lines that are indented further are not folded, and neither is what touches them.
        return all + (/^\s/.test(line) || /^\s/.test(before) ? "\n" : body[n - 1] === "" ? "" : " ") + line;
      }, "");
    }
    return out + (chomp === "-" ? "" : chomp === "+" ? "\n".repeat(lines.length - kept + 1) : kept ? "\n" : "");
  };
  /** What stands after a key or a dash, which may go on in the lines below. */
  const after = (text, parent, line) => {
    if (/^[|>]/.test(text)) return block(bare(text), parent, line);
    let whole = bare(text);
    // A text or a [ ] may go on, indented more than what holds it.
    const open = () => { try { const [, end] = flow(whole, 0, line); return whole.slice(end).trim() !== ""; } catch { return true; } };
    const quoted = /^["'[{]/.test(whole);
    let gap = 0;
    while (at < raw.length && (quoted ? open() : true)) {
      const next = raw[at], cleaned = quoted && /^["']/.test(whole) ? next.trimEnd() : bare(next);
      if (cleaned.trim() === "") { if (quoted) { at += 1; gap += 1; continue; } break; }
      if (indent(next) <= parent && !(quoted && /^\s*[\]}]/.test(next))) break;
      // Folded like a text block: one line end is a space, an empty line is a line end. A line of a
      // "text" that ends in a backslash goes on without either.
      const goes = /^["[{]/.test(whole) && /(^|[^\\])(\\\\)*\\$/.test(whole);
      whole = (goes ? whole.slice(0, -1) : whole) + (gap ? "\n".repeat(gap) : goes ? "" : " ") + cleaned.trim();
      gap = 0;
      at += 1;
    }
    const [value, end] = flow(whole, 0, line);
    if (whole.slice(end).trim() !== "") throw fault(line, "there is something after the value");
    if (!quoted && colon(whole) >= 0) throw fault(line, "a second key stands on the same line");
    return value;
  };
  const node = (least) => {
    skip();
    if (at >= raw.length || indent(raw[at]) < least) return null;
    if ((depth += 1) > 100) throw fault(at, "it is nested too deep");
    const column = indent(raw[at]);
    const text = raw[at].slice(column);
    let out;
    if (/^-(\s|$)/.test(text)) out = list(column);
    else if (colon(bare(text)) >= 0) out = map(column);
    else { const line = at; at += 1; out = after(text, least - 1, line); }
    depth -= 1;
    return out;
  };
  const list = (column) => {
    const out = [];
    for (skip(); at < raw.length && indent(raw[at]) === column && /^-(\s|$)/.test(raw[at].slice(column)); skip()) {
      const rest = raw[at].slice(column + 1), inner = rest.trimStart();
      const line = at;
      if (bare(rest).trim() === "") { at += 1; out.push(node(column + 1)); }
      else if (/^-(\s|$)/.test(inner) || colon(bare(inner)) >= 0) {
        // The dash is only indentation for what begins behind it.
        raw[at] = " ".repeat(column + 1 + rest.length - inner.length) + inner;
        out.push(node(column + 1));
      } else { at += 1; out.push(after(inner, column, line)); }
    }
    return out;
  };
  const map = (column) => {
    const out = {};
    for (skip(); at < raw.length && indent(raw[at]) === column; skip()) {
      const line = at, text = raw[at].slice(column), end = colon(text);
      if (/^(---|\.\.\.)/.test(text)) throw fault(line, "there is more than one document in it");
      if (end < 0 || /^[?-]\s/.test(text)) throw fault(line, "a key was expected here");
      const [key] = flow(text.slice(0, end), 0, line);
      const rest = text.slice(end + 1).trim();
      at += 1;
      let value;
      if (bare(` ${rest}`).trim() === "") {
        skip();
        // A list may stand as far left as the key it belongs to.
        value = at < raw.length && indent(raw[at]) === column && /^-(\s|$)/.test(raw[at].slice(column)) ? list(column) : node(column + 1);
      } else value = after(rest, column, line);
      put(out, String(key), value, line);
    }
    if (at < raw.length && indent(raw[at]) > column) throw fault(at, "this line is indented in a way that fits nowhere");
    return out;
  };
  skip();
  if (at < raw.length && /^---\s*(#.*)?$/.test(raw[at])) at += 1;
  const out = node(0);
  skip();
  if (at < raw.length && /^\.\.\.\s*$/.test(raw[at])) { at += 1; skip(); }
  if (at < raw.length) throw fault(at, /^---/.test(raw[at]) ? "there is more than one document in it" : "this line fits nowhere");
  return out;
}

/** The description as JSON text, whichever of the two it was written in. */
export function asJson(source) {
  return /^\s*[{[]/.test(source.replace(/^\uFEFF/, "")) ? source : JSON.stringify(readYaml(source));
}
