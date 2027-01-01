// One on-demand TypeScript language service. Its filesystem consists only of
// explicit snapshots and the installed compiler's standard library.
import { lstatSync, readFileSync } from "node:fs";
import { dirname, extname, isAbsolute, join, relative, resolve, sep } from "node:path";
import { isMainThread, parentPort, Worker, workerData } from "node:worker_threads";
import { readSource, sourceParser, supportedSourceExtensions } from "./parse-source.mjs";

const MAX_FILES = 16;
const MAX_BYTES = 2 * 1024 * 1024;
const MAX_DIAGNOSTICS = 24;
const TIMEOUT = 45_000;
const ROOT = "/selected/";

function selectedFiles(args) {
  if (!args.length || args.length > MAX_FILES) {
    throw new Error("Usage: node scripts/language-feedback.mjs [--json] <file> [up to 16 files]");
  }
  const files = new Map();
  let total = 0;
  for (const arg of args) {
    const name = relative(process.cwd(), resolve(arg));
    if (isAbsolute(name) || name.split(sep)[0] === ".." || !supportedSourceExtensions.has(extname(name))
        || /[\x00-\x1f\x7f:]/.test(name) || (sep === "/" && name.includes("\\"))) {
      throw new Error("Choose JavaScript or TypeScript files under the current folder.");
    }
    let path = process.cwd();
    for (const part of name.split(sep)) {
      path = join(path, part);
      const entry = lstatSync(path, { throwIfNoEntry: false });
      if (!entry || entry.isSymbolicLink() || !(entry.isFile() || entry.isDirectory())) {
        throw new Error("Use existing files without symbolic links.");
      }
    }
    const key = ROOT + name.split(sep).join("/");
    if (files.has(key)) continue;
    const text = readSource(path);
    total += Buffer.byteLength(text);
    if (total > MAX_BYTES) throw new Error("Select at most 2 MiB of source in total.");
    files.set(key, text);
  }
  return files;
}

function check(files) {
  const ts = sourceParser();
  const options = {
    strict: true, noEmit: true, skipDefaultLibCheck: true, allowJs: true, checkJs: true,
    target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.ESNext,
    moduleResolution: ts.ModuleResolutionKind.Bundler, jsx: ts.JsxEmit.Preserve,
    allowImportingTsExtensions: true, types: [],
  };
  const names = [...files.keys()];
  const libDir = dirname(ts.getDefaultLibFilePath(options));
  const defaultLib = "/lib/" + ts.getDefaultLibFileName(options);
  function read(name) {
    if (!files.has(name) && /^\/lib\/lib(?:\.[a-z0-9]+)*\.d\.ts$/.test(name)) {
      // The regex rules out directory separators, parent segments and arbitrary filenames.
      try { files.set(name, readFileSync(join(libDir, name.slice(5)), "utf8")); }
      catch (error) {
        if (error.code !== "ENOENT" || name === defaultLib) throw error;
        files.set(name, undefined);
      }
    }
    return files.get(name);
  }
  const service = ts.createLanguageService({
    getCompilationSettings: () => options,
    getCurrentDirectory: () => ROOT,
    getDefaultLibFileName: () => defaultLib,
    getScriptFileNames: () => names,
    getScriptVersion: () => "1",
    getScriptSnapshot: (name) => {
      const text = read(name);
      return text === undefined ? undefined : ts.ScriptSnapshot.fromString(text);
    },
    useCaseSensitiveFileNames: () => true,
    fileExists: (name) => read(name) !== undefined,
    readFile: read,
    readDirectory: () => [],
    getDirectories: () => [],
  });
  const errors = [], hints = [];
  const omitted = { errors: 0, hints: 0 };
  function record(name, kind, diagnostics) {
    for (const item of diagnostics) {
      const group = kind !== "suggestion" && item.category === ts.DiagnosticCategory.Error ? "errors" : "hints";
      const target = group === "errors" ? errors : hints;
      if (target.length >= MAX_DIAGNOSTICS) { omitted[group]++; continue; }
      const at = item.file?.getLineAndCharacterOfPosition(item.start ?? 0);
      const message = ts.flattenDiagnosticMessageText(item.messageText, " ").replace(/[\x00-\x1f\x7f-\x9f]/g, " ").slice(0, 300);
      target.push({ path: name.slice(ROOT.length), line: (at?.line ?? 0) + 1, column: (at?.character ?? 0) + 1, kind, code: item.code, message });
    }
  }
  try {
    for (const name of names) {
      record(name, "syntax", service.getSyntacticDiagnostics(name));
      record(name, "semantic", service.getSemanticDiagnostics(name));
      record(name, "suggestion", service.getSuggestionDiagnostics(name));
    }
    return { ok: !errors.length, checked: names.length, errors, hints, omitted };
  } finally {
    service.dispose();
  }
}

function report(result, json) {
  if (json) console.log(JSON.stringify(result));
  else {
    console.log(`Checked ${result.checked} selected file(s) with TypeScript. Imports outside the selection may be unresolved.`);
    for (const group of ["errors", "hints"]) {
      const rows = result[group];
      console.log(`${group === "errors" ? "Errors" : "IDE hints"} (${rows.length + result.omitted[group]})`);
      for (const row of rows) console.log(`${JSON.stringify(row.path)}:${row.line}:${row.column} TS${row.code} ${row.message}`);
      if (result.omitted[group]) console.log(`… ${result.omitted[group]} more`);
    }
  }
  process.exitCode = result.ok ? 0 : 1;
}

if (!isMainThread) {
  parentPort.postMessage(check(workerData));
} else {
  const json = process.argv[2] === "--json";
  try {
    const files = selectedFiles(process.argv.slice(json ? 3 : 2));
    // Bound even a pathological type graph. Do not start a project's tsserver or plugins.
    const worker = new Worker(new URL(import.meta.url), {
      workerData: files, resourceLimits: { maxOldGenerationSizeMb: 256 },
    });
    const timer = setTimeout(() => void worker.terminate(), TIMEOUT);
    let complete = false;
    worker.on("message", (result) => { complete = true; report(result, json); });
    worker.on("error", () => { /* a failed worker also emits exit */ });
    worker.on("exit", () => {
      clearTimeout(timer);
      if (!complete) {
        console.error("TypeScript could not finish. Check the installed dependencies or select a smaller scope.");
        process.exitCode = 2;
      }
    });
  } catch (error) {
    console.error(error.message);
    process.exitCode = 2;
  }
}
