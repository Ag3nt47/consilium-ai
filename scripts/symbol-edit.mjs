// Replaces exactly one declaration of a source file, and only the one that was read:
//   node scripts/symbol-edit.mjs <file> <name>                      prints it, with its mark
//   node scripts/symbol-edit.mjs <file> <name> --mark <mark> --with <file | ->
// The file stays as it was when the declaration changed since it was printed, when the name means
// more than one, when the new text no longer declares it, or when the file would no longer parse.
import { createHash } from "node:crypto";
import { closeSync, fsyncSync, lstatSync, openSync, realpathSync, renameSync, rmSync, writeSync } from "node:fs";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseSourceText, SOURCE_LIMIT, sourceSymbols, supportedSourceExtensions } from "./source-outline.mjs";
import { readSource, sourceParser } from "./parse-source.mjs";
import { bracketFaults, lineOf, textLanguage, textSymbols } from "./text-outline.mjs";
import { programFault } from "./syntax-programs.mjs";

const USAGE = "Usage: node scripts/symbol-edit.mjs <file> <name> [--mark <mark> --with <file | ->]";
const script = (file) => supportedSourceExtensions.has(extname(file).toLowerCase());
const markOf = (text) => createHash("sha256").update(text.replace(/\r\n/g, "\n")).digest("hex").slice(0, 12);

function symbolsOf(file, text) {
  // Restoring CRLF and retaining the surrounding source can push a valid replacement over the file limit.
  if (Buffer.byteLength(text) > SOURCE_LIMIT) throw new Error("The edited file would exceed 1 MiB.");
  if (!script(file)) return textSymbols(file, text);
  const ts = sourceParser();
  return sourceSymbols(ts, parseSourceText(ts, file, text));
}

const span = (text, one) => { const first = lineOf(text, one.from), last = lineOf(text, one.to); return first === last ? first : `${first}-${last}`; };

function only(symbols, name, text, which) {
  const named = symbols.filter((one) => one.name === name);
  if (named.length === 1) return named[0];
  if (named.length) throw new Error(`${which} declares ${JSON.stringify(name)} ${named.length} times, on lines ${named.map((one) => lineOf(text, one.from)).join(", ")}. Edit it by hand.`);
  const near = symbols.map((one) => one.name).filter((one) => one.toLowerCase().includes(name.toLowerCase()) || one.endsWith(`.${name}`)).slice(0, 5);
  throw new Error(`${which} does not declare ${JSON.stringify(name)}.${near.length ? ` It has ${near.join(", ")}.` : ""}`);
}

/** The whole new text of the file, or an Error that says why it is not made. */
export function withReplaced(file, text, name, mark, fresh) {
  const old = only(symbolsOf(file, text), name, text, "The file");
  const now = text.slice(old.from, old.to);
  if (markOf(now) !== mark) throw new Error(`${JSON.stringify(name)} is not as it was when it was read (its mark is ${markOf(now)} now). Read it again.`);
  const ends = /\r\n/.test(text) ? "\r\n" : "\n";
  const put = fresh.replace(/^(?:[ \t]*\r?\n)+/, "").replace(/\s+$/, "").replace(/\r?\n/g, ends);
  if (!put) throw new Error("The new text is empty. Remove a declaration by hand.");
  // A declaration that begins its line is given with its indentation; the file has it already.
  const indent = /[ \t]*$/.exec(text.slice(0, old.from))[0];
  const replacement = indent && put.startsWith(indent) ? put.slice(indent.length) : put;
  const whole = text.slice(0, old.from) + replacement + text.slice(old.to);
  if (!script(file)) {
    const known = new Set(bracketFaults(file, text).map((fault) => fault.replace(/^\d+: /, "")));
    const bad = bracketFaults(file, whole).find((fault) => !known.has(fault.replace(/^\d+: /, "")));
    if (bad) throw new Error(`The file would no longer be whole, line ${bad}`);
  }
  const next = only(symbolsOf(file, whole), name, whole, "The new text");
  // A parse and a unique name are not enough: extra statements, bindings or
  // members can parse too, or a comment can consume unchanged source.
  // Text outlines are approximate; their spans do not provide this AST guarantee.
  if (script(file) && (next.from !== old.from || next.to !== old.from + replacement.length || next.kind !== old.kind)) {
    throw new Error("Replace exactly the selected declaration; keep its outline kind unchanged.");
  }
  return whole;
}

function save(file, text) {
  const mode = lstatSync(file).mode, draft = join(dirname(file), `.symbol-edit-${process.pid}.tmp${extname(file)}`);
  const handle = openSync(draft, "wx", mode);
  try { writeSync(handle, text); fsyncSync(handle); } finally { closeSync(handle); }
  try {
    const before = programFault(file, text), after = programFault(draft, text);
    if (after && before === "") throw new Error(`The file would no longer parse, line ${after}`);
    renameSync(draft, file);
  } catch (error) { rmSync(draft, { force: true }); throw error; }
}

function main([file, name, ...rest]) {
  if (!file || !name || (rest.length && !(rest.length === 4 && rest[0] === "--mark" && rest[2] === "--with"))) throw new Error(USAGE);
  if (!script(file) && !textLanguage(file)) throw new Error("This kind of file has no declarations that can be found.");
  // The place a link leads to is changed, and the link stays one.
  const place = realpathSync(file), text = readSource(place);
  if (!rest.length) {
    const one = only(symbolsOf(place, text), name, text, "The file"), now = text.slice(one.from, one.to);
    console.log(`${JSON.stringify(file)} ${span(text, one)} ${one.kind} ${one.name}, mark ${markOf(now)}`);
    console.log(/[ \t]*$/.exec(text.slice(0, one.from))[0] + now);
    return;
  }
  const whole = withReplaced(place, text, name, rest[1], readSource(rest[3] === "-" ? 0 : rest[3]));
  if (whole === text) { console.log("Nothing changed: the new text is the same."); return; }
  if (readSource(place) !== text) throw new Error("The file changed in the meantime. Read it again.");
  save(place, whole);
  const one = only(symbolsOf(place, whole), name, whole, "The file");
  console.log(`${JSON.stringify(file)} ${span(whole, one)} ${one.kind} ${one.name} replaced, mark ${markOf(whole.slice(one.from, one.to))}`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { main(process.argv.slice(2)); } catch (error) { console.error(error.message); process.exitCode = 1; }
}
