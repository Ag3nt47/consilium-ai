// Declarations and their line spans in languages that have no parser here, and a check that the
// brackets and quotes of a file close. It reads the text once: comments and strings are blanked
// first, so a brace in a message is never taken for one of the program. It runs no program and
// imports nothing, so the app's outline and the command line share it.
//
// It is a reader's map and no compiler: a macro that writes declarations is not seen through.

const C_LIKE = { line: ["//"], block: ["/*", "*/"], quotes: ['"', "'"], brackets: true };
const LANGUAGES = {
  Rust: { ...C_LIKE, files: [".rs"], nested: true, quotes: ['"'], rust: true },
  Python: { files: [".py", ".pyi"], line: ["#"], quotes: ['"', "'"], triple: ['"""', "'''"], brackets: true, indent: true },
  Go: { ...C_LIKE, files: [".go"], raw: ["`"] },
  Java: { ...C_LIKE, files: [".java"], triple: ['"""'] },
  Kotlin: { ...C_LIKE, files: [".kt", ".kts"], triple: ['"""'], nested: true, inside: ["${", "{", "}"] },
  "C#": { ...C_LIKE, files: [".cs"], triple: ['"""'], sharp: true },
  Swift: { ...C_LIKE, files: [".swift"], quotes: ['"'], triple: ['"""'], nested: true, inside: ["\\(", "(", ")"] },
  "C and C++": { ...C_LIKE, files: [".c", ".h", ".cc", ".cpp", ".cxx", ".hh", ".hpp", ".hxx", ".m", ".mm"], cpp: true },
  PHP: { ...C_LIKE, files: [".php"], line: ["//", "#"], php: true },
  CSS: { files: [".css"], line: [], block: ["/*", "*/"], quotes: ['"', "'"], brackets: true },
  SCSS: { files: [".scss", ".less"], line: ["//"], block: ["/*", "*/"], quotes: ['"', "'"], brackets: true, css: true },
  Shell: { files: [".sh", ".bash", ".zsh"], line: ["#"], quotes: ['"', "'"], shell: true },
  PowerShell: { files: [".ps1", ".psm1"], line: ["#"], block: ["<#", "#>"], quotes: ['"', "'"], power: true, brackets: true },
  TOML: { files: [".toml"], line: ["#"], quotes: ['"', "'"], triple: ['"""', "'''"] },
  Markdown: { files: [".md", ".mdx"], line: [], quotes: [] },
};
const BY_FILE = new Map(Object.entries(LANGUAGES).flatMap(([name, language]) => language.files.map((file) => [file, { name, ...language }])));
export const textOutlineExtensions = new Set(BY_FILE.keys());
export const textLanguage = (file) => BY_FILE.get(/\.[^.\\/]+$/.exec(file)?.[0]?.toLowerCase() ?? "") ?? null;

/** `text` with every comment and string blanked, position for position, and what never closed. */
export function blank(text, language) {
  const out = text.split(""), faults = [];
  const wipe = (from, to) => { for (let at = from; at < to; at++) if (out[at] !== "\n" && out[at] !== "\r") out[at] = " "; };
  const { line = [], block, quotes = [], triple = [], raw = [], nested, inside } = language;
  const word = (at) => /[\w$]/.test(text[at] ?? "");
  /** Reads a string that begins at `at`; returns where it ends, or null when nothing begins there. */
  function string(at) {
    const here = text[at];
    if (language.rust) {
      const found = !word(at - 1) && /^(?:b|c|br|cr|r)?(#*)"/.exec(text.slice(at, at + 260));
      if (found && /r/.test(found[0]) ) return until(at, at + found[0].length, `"${found[1]}`, false);
      if (found && !found[1]) return until(at, at + found[0].length, '"', true);
      // 'a' is a character and 'a a lifetime.
      if (here === "'") { const char = /^'(?:\\(?:x[0-9a-fA-F]{2}|u\{[^}\n]{1,8}\}|.)|[^\\'\n])'/su.exec(text.slice(at, at + 16)); return char ? at + char[0].length : null; }
      return null;
    }
    if (language.cpp && here === "R" && text[at + 1] === '"' && !word(at - 1)) {
      const found = /^R"([^()\\\s]{0,16})\(/.exec(text.slice(at, at + 20));
      if (found) return until(at, at + found[0].length, `)${found[1]}"`, false);
    }
    if (language.cpp && here === "'" && /[0-9a-fA-F]/.test(text[at - 1] ?? "") && /[0-9a-fA-F]/.test(text[at + 1] ?? "")) return null; // 1'000
    if (language.sharp && /^(?:@\$?|\$@)"/.test(text.slice(at, at + 3))) {
      let end = text.indexOf('"', at) + 1;
      while (end < text.length) { if (text[end] === '"') { if (text[end + 1] !== '"') return end + 1; end++; } end++; }
      faults.push({ at, what: "This string never closes." });
      return text.length;
    }
    if (language.power && /^@["']\r?\n/.test(text.slice(at, at + 4))) return until(at, at + 2, `\n${text[at + 1]}@`, false);
    const three = triple.find((mark) => text.startsWith(mark, at));
    if (three) return until(at, at + three.length, three, language.name !== "Kotlin");
    if (raw.includes(here)) return until(at, at + 1, here, false);
    if (!quotes.includes(here)) return null;
    // A mark of one line that is not closed there: an apostrophe in a here-document, say.
    for (let end = at + 1; end < text.length; end++) {
      if (inside && text.startsWith(inside[0], end)) { end = skipInside(end + inside[0].length) - 1; continue; }
      const escape = language.power ? "`" : "\\";
      if (text[end] === escape && !(language.shell && here === "'") && !(language.power && here === "'") && !(language.name === "TOML" && here === "'")) { end++; continue; }
      if (text[end] === here) return end + 1;
      if (text[end] === "\n" && !language.shell && !language.php && !language.power) { faults.push({ at, what: "This string does not close on its line." }); return end; }
    }
    faults.push({ at, what: "This string never closes." });
    return text.length;
  }
  function skipInside(at) {
    for (let depth = 1; at < text.length; at++) {
      const end = string(at);
      if (end !== null) { at = end - 1; continue; }
      if (text[at] === inside[1]) depth++;
      else if (text[at] === inside[2] && --depth === 0) return at + 1;
    }
    return at;
  }
  function until(at, from, mark, escapes) {
    for (let end = from; end < text.length; end++) {
      if (escapes && text[end] === "\\") { end++; continue; }
      if (inside && escapes && text.startsWith(inside[0], end)) { end = skipInside(end + inside[0].length) - 1; continue; }
      if (text.startsWith(mark, end)) return end + mark.length;
    }
    faults.push({ at, what: "This string never closes." });
    return text.length;
  }
  let at = 0;
  if (language.php) { const open = text.search(/<\?(?:php|=)/); at = open < 0 ? text.length : open; wipe(0, at); }
  while (at < text.length) {
    if (language.php && text.startsWith("?>", at)) { const open = text.slice(at).search(/<\?(?:php|=)/), end = open < 0 ? text.length : at + open; wipe(at, end); at = end; continue; }
    if (line.some((mark) => text.startsWith(mark, at)) && !(language.shell && !/[\s;(]|^$/.test(text[at - 1] ?? "")) && !(language.php && text.startsWith("#[", at))) {
      const end = text.indexOf("\n", at), stop = end < 0 ? text.length : end;
      wipe(at, stop); at = stop; continue;
    }
    if (block && text.startsWith(block[0], at)) {
      let depth = 1, end = at + block[0].length;
      while (end < text.length && depth) {
        if (text.startsWith(block[1], end)) { depth--; end += block[1].length; }
        else if (nested && text.startsWith(block[0], end)) { depth++; end += block[0].length; }
        else end++;
      }
      if (depth) faults.push({ at, what: "This comment never closes." });
      wipe(at, end); at = end; continue;
    }
    if (language.shell && text.startsWith("<<", at) && text[at + 2] !== "<") {
      const mark = /^<<(-?)\s*(?:\\?(\w+)|"([^"\n]+)"|'([^'\n]+)')/.exec(text.slice(at, at + 120)), begin = text.indexOf("\n", at);
      if (mark && begin > 0) {
        const name = mark[2] ?? mark[3] ?? mark[4], rest = text.slice(begin + 1);
        const close = new RegExp(`^${mark[1] ? "\\t*" : ""}${name.replace(/[^\w]/g, "\\$&")}\\r?$`, "m").exec(rest);
        const end = close ? begin + 1 + close.index + close[0].length : text.length;
        if (!close) faults.push({ at, what: `This text never ends with ${name}.` });
        wipe(begin + 1, end);
        at += mark[0].length; continue;
      }
    }
    if (language.shell && text[at] === "\\") { at += 2; continue; }
    const end = string(at);
    if (end !== null) { wipe(at + 1, end - 1); at = end; } else at++;
  }
  return { code: out.join(""), faults };
}

const CLOSES = { "{": "}", "(": ")", "[": "]" };
/** Every bracket with the place of its partner, and those that have none. */
function pairs(code, skip) {
  const open = [], partner = new Map(), faults = [];
  for (let at = 0; at < code.length; at++) {
    if (CLOSES[code[at]]) open.push(at);
    else if ("})]".includes(code[at]) && !skip) {
      const from = open.pop();
      if (from === undefined || CLOSES[code[from]] !== code[at]) {
        faults.push(from === undefined ? { at, what: `This “${code[at]}” closes nothing.` } : { at, what: `This “${code[at]}” meets a “${code[from]}”`, opened: from });
        return { partner, faults };
      }
      partner.set(from, at);
    } else if ("})]".includes(code[at])) { const from = open.findLastIndex((one) => CLOSES[code[one]] === code[at]); if (from >= 0) { partner.set(open[from], at); open.length = from; } }
  }
  for (const from of open.slice(-1)) faults.push({ at: from, what: `This “${code[from]}” never closes.` });
  return { partner, faults: skip ? [] : faults };
}

const lineOf = (text, at) => { let line = 1; for (let next = text.indexOf("\n"); next >= 0 && next < at; next = text.indexOf("\n", next + 1)) line++; return line; };

/** What does not close, one line each: "12: This “{” never closes." Empty for a language that is not read. */
export function bracketFaults(file, text) {
  const language = textLanguage(file);
  // A shell script quotes inside quotes; only a shell can say (local-preflight.mjs asks one).
  if (!language || language.name === "Markdown" || language.shell) return [];
  const read = blank(text, language), { faults } = read;
  // A macro may hold half a pair, and its other half is in the next one.
  const code = language.cpp ? read.code.replace(/^[ \t]*#(?:[^\n]*\\\r?\n)*[^\n]*/gm, (found) => found.replace(/[^\n]/g, " ")) : read.code;
  const all = faults.map((fault) => ({ ...fault }));
  // The two branches of a preprocessor condition may each open the same brace.
  if (!all.length && language.brackets && !(language.cpp && /^[ \t]*#[ \t]*(?:else|elif)/m.test(read.code)) && !(language.sharp && /^[ \t]*#(?:else|elif)/m.test(code))) all.push(...pairs(code, false).faults);
  return all.slice(0, 6).map(({ at, what, opened }) => `${lineOf(text, at)}: ${what}${opened === undefined ? "" : ` of line ${lineOf(text, opened)}.`}`);
}

const NAME = "[A-Za-z_$][\\w$]*";
/** kind, how it begins, and whether what is inside belongs to it by name. */
const RULES = {
  Rust: [
    ["function", `(?:pub(?:\\([^)]*\\))?\\s+)?(?:default\\s+)?(?:const\\s+)?(?:async\\s+)?(?:unsafe\\s+)?(?:extern\\s+"\\s*"\\s+)?fn\\s+(${NAME})`],
    ["impl", `(?:unsafe\\s+)?impl\\b(?:\\s*<[^{]*?>(?=\\s))?\\s+([^{;]+?)\\s*(?:\\bwhere\\b[^{]*)?(?=\\{)`, true],
    ["struct|enum|union|trait|mod", `(?:pub(?:\\([^)]*\\))?\\s+)?(?:unsafe\\s+)?(?:auto\\s+)?(struct|enum|union|trait|mod)\\s+(${NAME})`, true],
    ["type|const|static", `(?:pub(?:\\([^)]*\\))?\\s+)?(type|const|static)\\s+(?:mut\\s+)?(${NAME})\\s*[:=<]`],
    ["macro", `macro_rules!\\s*(${NAME})`],
  ],
  Go: [
    ["method", `func\\s*\\(\\s*(?:${NAME}\\s+)?\\*?\\s*(${NAME})(?:\\[[^\\]]*\\])?\\s*\\)\\s*(${NAME})`, false, (found) => `${found[1]}.${found[2]}`],
    ["function", `func\\s+(${NAME})`], ["type", `type\\s+(${NAME})\\b`], ["const|var", `(const|var)\\s+(${NAME})\\b`],
  ],
  Kotlin: [
    ["class|interface|object", `(?:(?:public|private|internal|protected|open|abstract|sealed|data|inner|enum|annotation|value|companion|fun)\\s+)*(class|interface|object)\\s+(${NAME})`, true],
    ["function", `(?:(?:public|private|internal|protected|open|abstract|override|suspend|inline|operator|infix|tailrec|external|final|actual|expect)\\s+)*fun\\s+(?:<[^>]*>\\s*)?(?:[\\w.<>?]+\\.)?(${NAME})\\s*\\(`],
  ],
  Swift: [
    ["class|struct|enum|protocol|extension|actor", `(?:(?:public|private|internal|fileprivate|open|final|indirect)\\s+)*(class|struct|enum|protocol|extension|actor)\\s+(${NAME}(?:\\.${NAME})*)`, true],
    ["function", `(?:@\\w+\\s+)*(?:(?:public|private|internal|fileprivate|open|final|static|class|override|mutating|nonisolated)\\s+)*func\\s+(${NAME})`],
  ],
  PHP: [
    ["class|interface|trait|enum", `(?:(?:final|abstract|readonly)\\s+)*(class|interface|trait|enum)\\s+(${NAME})`, true],
    ["function", `(?:(?:public|private|protected|static|final|abstract)\\s+)*function\\s+&?\\s*(${NAME})`],
  ],
  Shell: [["function", `(?:function\\s+)?([\\w:.-]+)\\s*\\(\\s*\\)\\s*(?=[\\n{(])`], ["function", `function\\s+([\\w:.-]+)\\s*(?=\\{)`]],
  PowerShell: [["class|enum", `(class|enum)\\s+(${NAME})`, true], ["function", `(?:function|filter)\\s+([\\w:-]+)`]],
};
const TYPES = "(?:(?:public|private|protected|internal|static|final|abstract|sealed|partial|strictfp|readonly|unsafe|non-sealed|file|export|template\\s*<[^{;]*?>|typedef|inline|constexpr)\\s+)*";
const METHOD = `(?:template\\s*<[^{;]*?>\\s*)?(?:[\\w:<>,.?&*\\[\\]~]+[\\s*&]+)*?([~\\w$]+(?:::[~\\w$]+)*)\\s*\\([^;{}]*\\)\\s*(?:const\\b|noexcept(?:\\([^)]*\\))?|override\\b|final\\b|throws\\s+[\\w.,\\s]+|where\\s[^{;]+|->\\s*[\\w:<>,*&\\s]+|:\\s*[\\w:<>]+\\s*[({][^;]*?)?\\s*(?=\\{)`;
RULES.Java = [["class|interface|enum|record|@interface", `${TYPES}(class|interface|enum|record|@interface)\\s+(${NAME})`, true], ["method", METHOD]];
RULES["C#"] = [["namespace|class|interface|struct|enum|record", `${TYPES}(namespace|class|interface|struct|enum|record)\\s+(${NAME}(?:\\.${NAME})*)`, true], ["method", METHOD]];
RULES["C and C++"] = [["namespace|class|struct|union|enum", `${TYPES}(namespace|class|struct|union|enum(?:\\s+class)?)\\s+(${NAME}(?:::${NAME})*)\\s*(?:final\\s*)?(?::[^:;{}][^;{}]*)?(?=\\{)`, true], ["function", METHOD]];
const NOT_A_NAME = new Set("if for foreach while switch catch return else new using lock sizeof do try throw synchronized fixed unless elif when defined alignof decltype await yield".split(" "));

/** The declarations of `text`, first to last: { kind, name, from, to } with places in the text. */
export function textSymbols(file, text) {
  const language = textLanguage(file);
  if (!language) throw new Error("This kind of file cannot be outlined.");
  if (language.name === "Markdown") return headings(text);
  if (language.name === "TOML") return tables(text, blank(text, language).code);
  const { code } = blank(text, language);
  if (language.indent) return python(text, code);
  const { partner } = pairs(code, true);
  return language.name === "CSS" || language.css ? rules(text, code, partner) : declared(text, code, partner, RULES[language.name]);
}

const lineStart = (text, at) => text.lastIndexOf("\n", at - 1) + 1;
const withoutEnd = (text, from, to) => { while (to > from && /\s/.test(text[to - 1])) to--; return to; };

/** Attributes, annotations and comments that stand directly above belong to what they are about. */
function above(text, code, from) {
  let first = lineStart(text, from);
  while (first > 0) {
    const before = lineStart(text, first - 1), line = code.slice(before, first).trim();
    if (!/^(?:#!?\[.*\]|@[\w.]+(?:\(.*\))?|\[[\w.]+(?:\(.*\))?(?:,.*)?\])$/.test(line)) break;
    first = before;
  }
  return first;
}

function declared(text, code, partner, kinds) {
  const found = [];
  for (const [kinds_, pattern, holds = false, named] of kinds) {
    const words = kinds_.split("|"), several = words.length > 1;
    for (const match of code.matchAll(new RegExp(`(?<=^|[;{}\\n])[ \\t]*${pattern}`, "gm"))) {
      const kind = several ? match[1].replace(/\s+/g, " ") : words[0];
      const name = (named ? named(match) : match[several ? 2 : 1]).replace(/\s+/g, " ").trim();
      if (NOT_A_NAME.has(name) || /^\s*(?:return|else|new|throw|case)\b/.test(match[0])) continue;
      // "public:" in C++ is about what follows, not a part of it.
      const from = match.index + /^[ \t]*(?:(?:public|private|protected)[ \t]*:(?!:)\s*)?/.exec(match[0])[0].length;
      let end = match.index + match[0].length;
      while (end < code.length && !"{;".includes(code[end])) {
        if ("([".includes(code[end]) && partner.has(end)) { end = partner.get(end) + 1; continue; }
        // What needs no body or semicolon ends with its line: Go, Kotlin, Swift, shell.
        if (code[end] === "\n" && ["type", "const", "var", "function", "class", "interface", "object"].includes(kind) && !kindsNeedMark(kinds) && !/^\s*(?:\{|=|:|->|where\b|\.)/.test(code.slice(end)) && !/[=,(:|&+-]\s*$/.test(code.slice(from, end))) break;
        end++;
      }
      const to = code[end] === "{" && partner.has(end) ? partner.get(end) + 1 : code[end] === ";" ? end + 1 : end;
      found.push({ kind, name, from: above(text, code, from), to: withoutEnd(text, from, to), holds, body: code[end] === "{" });
    }
  }
  found.sort((a, b) => a.from - b.from || b.to - a.to);
  const out = [], around = [];
  for (const one of found) {
    while (around.length && around.at(-1).to <= one.from) around.pop();
    const outer = around.at(-1);
    // What a function declares for itself is its own business; two rules can see the same place.
    if (outer && !outer.holds) continue;
    if (out.some((known) => known.from === one.from && known.to === one.to)) continue;
    const name = outer ? `${outer.short}.${one.name}` : one.name;
    around.push({ ...one, short: outer && one.kind !== "impl" ? `${outer.short}.${one.name}` : one.name.replace(/^.*\bfor\s+/, "").replace(/<.*$/, "") });
    out.push({ kind: one.kind, name, from: one.from, to: one.to });
  }
  return out;
}
/** Rust, Java, C# and C end every declaration with a mark, so a line end says nothing there. */
const kindsNeedMark = (kinds) => kinds === RULES.Rust || kinds === RULES.Java || kinds === RULES["C#"] || kinds === RULES["C and C++"];

function python(text, code) {
  const lines = code.split("\n"), starts = [];
  let at = 0, depth = 0;
  // Only a line that begins a statement counts: inside brackets the indentation means nothing.
  for (const line of lines) {
    starts.push({ at, line, inside: depth > 0, indent: /^[ \t]*/.exec(line)[0].replace(/\t/g, "        ").length });
    for (const char of line) if ("([{".includes(char)) depth++; else if (")]}".includes(char)) depth = Math.max(0, depth - 1);
    at += line.length + 1;
  }
  const out = [], around = [];
  for (let row = 0; row < starts.length; row++) {
    const { line, indent, inside } = starts[row], found = !inside && /^\s*(?:async\s+)?(def|class)\s+(\w+)/.exec(line);
    if (inside || !line.trim()) continue;
    while (around.length && around.at(-1).indent >= indent) around.pop();
    if (!found) continue;
    let last = row;
    for (let next = row + 1; next < starts.length; next++) {
      if (!starts[next].inside && starts[next].line.trim() && starts[next].indent <= indent) break;
      if (starts[next].line.trim() || starts[next].inside) last = next;
    }
    let first = row;
    while (first > 0 && starts[first - 1].indent === indent && /^\s*@/.test(starts[first - 1].line)) first--;
    const outer = around.at(-1), kind = found[1] === "class" ? "class" : outer?.kind === "class" ? "method" : "function";
    const name = outer ? `${outer.name}.${found[2]}` : found[2];
    around.push({ indent, kind, name });
    if (outer && outer.kind !== "class") continue;
    out.push({ kind, name, from: starts[first].at, to: withoutEnd(text, starts[row].at, starts[last].at + starts[last].line.length) });
  }
  return out;
}

function rules(text, code, partner) {
  const out = [];
  const walk = (from, to, prefix) => {
    for (let at = from, begin = from; at < to; at++) {
      if (code[at] === ";") { begin = at + 1; continue; }
      if (code[at] !== "{" || !partner.has(at)) continue;
      const end = partner.get(at), first = begin + /^\s*/.exec(code.slice(begin, at))[0].length, name = text.slice(first, at).replace(/\/\*.*?\*\//gs, " ").replace(/\s+/g, " ").trim();
      if (name && !name.startsWith("#{")) {
        out.push({ kind: name.startsWith("@") ? "at-rule" : "rule", name: prefix + name, from: first, to: end + 1 });
        if (/^@(?:media|supports|layer|container|scope)/.test(name)) walk(at + 1, end, `${name} `);
      }
      at = end; begin = end + 1;
    }
  };
  walk(0, code.length, "");
  return out;
}

function headings(text) {
  const out = [], open = [];
  let at = 0, fence = null;
  for (const line of text.split("\n")) {
    const mark = /^ {0,3}(`{3,}|~{3,})/.exec(line);
    if (mark) {
      const run = mark[1], rest = line.slice(mark[0].length);
      // Only an opener can carry a language label. Inside a fence it is example text.
      if (fence) {
        if (run[0] === fence[0] && run.length >= fence.length && /^[ \t]*\r?$/.test(rest)) fence = null;
      } else if (run[0] === "~" || !rest.includes("`")) {
        fence = run;
      }
    }
    const found = !fence && !mark && /^(#{1,6})\s+(.+?)\s*#*\s*$/.exec(line);
    if (found) {
      while (open.length && open.at(-1).level >= found[1].length) open.pop().one.to = at;
      const one = { kind: `h${found[1].length}`, name: found[2], from: at, to: text.length };
      out.push(one); open.push({ level: found[1].length, one });
    }
    at += line.length + 1;
  }
  for (const one of out) one.to = withoutEnd(text, one.from, one.to);
  return out;
}

function tables(text, code) {
  const found = [...code.matchAll(/^[ \t]*\[\[?[^\n]*\]\]?[ \t]*\r?$/gm)].map((match) => ({ kind: "table", name: text.slice(match.index, match.index + match[0].length).trim().replace(/^\[+|\]+$/g, "").trim(), from: match.index, to: code.length }));
  found.forEach((one, at) => { one.to = withoutEnd(text, one.from, found[at + 1]?.from ?? text.length); });
  return found;
}

const clip = (text) => (text.length > 140 ? `${text.slice(0, 139)}…` : text);
/** The same rows the JavaScript outline gives: "12-40 function name". */
export function outlineText(file, text, scope, filter, limit = 100) {
  let symbols = textSymbols(file, text);
  if (scope) {
    const outer = symbols.find((one) => one.name === scope);
    if (!outer) throw new Error(`“${scope}” is not declared in this file.`);
    symbols = symbols.filter((one) => one !== outer && one.from >= outer.from && one.to <= outer.to);
  }
  const wanted = filter ? symbols.filter((one) => one.name.toLowerCase().includes(filter.toLowerCase())) : symbols;
  const rows = wanted.slice(0, limit).map((one) => { const first = lineOf(text, one.from), last = lineOf(text, one.to); return `${first === last ? first : `${first}-${last}`} ${one.kind} ${clip(one.name)}`; });
  return { rows, omitted: wanted.length - rows.length };
}
export { lineOf };
